//! Folders of scripts and procedures, kept in the search memory.
//!
//! The files stay where they are and are only read. PostgreSQL holds their text and vectors and
//! answers the searches. Qdrant, when configured, gets a copy to look at.

use crate::pg_store::PgStore;
use crate::sentinel_inventory::{require_admin, ApiError};
use crate::NeroControlPlane;
use axum::{
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use jiff::Timestamp;
use nero_contracts::MemoryChoice;
use nero_harness::compute_descriptor_sha256;
use nero_model_router::{EmbeddingsRequest, ModelRouter};
use nero_sentinel::library::{read_page, Page, PageKind, MAX_FILE_BYTES};
use nero_sentinel::notes::NoteEngine;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// Goes up when files must be cut again although they did not change.
const READER_VERSION: u32 = 3;
const MAX_FILES: usize = 20_000;
const SCAN_EVERY: Duration = Duration::from_secs(3_600);
const EMBED_BATCH: i64 = 16;
const NEAREST: i64 = 40;
const MAX_PARTS_PER_FILE: usize = 2;
const DIMENSIONS: usize = 1024;
const RANK_SMOOTHING: f64 = 60.0;
/// Weight of words against meaning, which counts 1. With equal weights common words pushed answers
/// down.
const WORDS_WEIGHT: f64 = 0.25;
/// Measured with this model only: similarity up to 0.467 for questions about something else, and
/// from 0.482 for questions that the library answers.
const MEASURED_MODEL: &str = "bge-m3";
const FAR_BELOW: f64 = 0.47;
/// Documents linked to the first two, added to the answer. Two more answers of 55 (ADR-0037).
const LINKS_OF_FIRST: usize = 2;
const MAX_LINKED: i64 = 2;
const MAX_READ_CHARS: usize = 16_000;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Folder {
    name: String,
    /// `Work` or `Personal`, never `All`.
    area: MemoryChoice,
    path: PathBuf,
}

/// Reads `name:work=/path` and `name:personal=/path`, separated by commas.
fn folders_from(setting: &str) -> Result<Vec<Folder>, String> {
    let mut folders: Vec<Folder> = Vec::new();
    for entry in setting.split(',').map(str::trim).filter(|e| !e.is_empty()) {
        let (label, path) = entry
            .split_once('=')
            .ok_or_else(|| format!("'{entry}' is not name:area=/path"))?;
        let (name, area) = label
            .split_once(':')
            .ok_or_else(|| format!("'{label}' must say work or personal, as in {label}:work"))?;
        let area = match area {
            "work" => MemoryChoice::Work,
            "personal" => MemoryChoice::Personal,
            other => return Err(format!("unknown area '{other}'")),
        };
        if !nero_sentinel::fleet::is_valid_target_name(name) {
            return Err(format!("'{name}' is not a valid name"));
        }
        if !Path::new(path).is_absolute() || folders.iter().any(|f| f.name == name) {
            return Err(format!("'{name}' needs its own name and a full path"));
        }
        folders.push(Folder {
            name: name.to_string(),
            area,
            path: PathBuf::from(path),
        });
    }
    Ok(folders)
}

#[derive(Debug, Clone, Default, Serialize)]
pub(crate) struct FolderState {
    files: usize,
    read_at: Option<Timestamp>,
    error: Option<String>,
}

pub(crate) struct Library {
    folders: Vec<Folder>,
    setting_error: Option<String>,
    states: Mutex<BTreeMap<String, FolderState>>,
    /// Held while folders are read and indexed.
    working: tokio::sync::Mutex<()>,
}

impl Library {
    pub(crate) fn from_env() -> Self {
        Self::of(&std::env::var("NERO_LIBRARY").unwrap_or_default())
    }

    pub(crate) fn of(setting: &str) -> Self {
        let parsed = folders_from(setting);
        let setting_error = parsed.as_ref().err().cloned();
        if let Some(error) = &setting_error {
            eprintln!("[library] NERO_LIBRARY: {error}");
        }
        Self {
            folders: parsed.unwrap_or_default(),
            setting_error,
            states: Mutex::default(),
            working: tokio::sync::Mutex::new(()),
        }
    }

    fn note_state(&self, name: &str, state: FolderState) {
        self.states
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(name.to_string(), state);
    }
}

struct ScannedFile {
    path: String,
    fingerprint: String,
    page: Page,
}

/// Every readable file below a folder. Links and hidden names are not followed.
fn scan(root: &Path) -> Result<Vec<ScannedFile>, String> {
    let mut found = Vec::new();
    let mut open = vec![root.to_path_buf()];
    while let Some(folder) = open.pop() {
        // One unreadable folder stops the scan: its files would look deleted.
        let entries = std::fs::read_dir(&folder).map_err(|e| format!("cannot be read: {e}"))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("cannot be read: {e}"))?;
            let kind = entry
                .file_type()
                .map_err(|e| format!("cannot be read: {e}"))?;
            if entry.file_name().to_string_lossy().starts_with('.') || kind.is_symlink() {
                continue;
            }
            let path = entry.path();
            if kind.is_dir() {
                open.push(path);
                continue;
            }
            let small = entry
                .metadata()
                .is_ok_and(|m| m.len() <= MAX_FILE_BYTES as u64);
            let Some(relative) = path.strip_prefix(root).ok().filter(|_| small) else {
                continue;
            };
            let relative = relative.to_string_lossy().replace('\\', "/");
            let Ok(bytes) = std::fs::read(&path) else {
                return Err(format!("cannot be read: {relative}"));
            };
            // Old scripts are often in Latin-1. What is not UTF-8 becomes a question mark.
            let text = String::from_utf8_lossy(&bytes);
            let Some(page) = read_page(&relative, &text) else {
                continue;
            };
            if found.len() == MAX_FILES {
                return Err(format!("has more than {MAX_FILES} files"));
            }
            found.push(ScannedFile {
                fingerprint: compute_descriptor_sha256(&serde_json::json!([
                    READER_VERSION,
                    relative,
                    text
                ])),
                path: relative,
                page,
            });
        }
    }
    Ok(found)
}

fn uri(folder: &str, path: &str) -> String {
    format!("library:{folder}/{path}")
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct FoundPart {
    /// `folder/path`, to name as the source.
    pub(crate) source: String,
    pub(crate) title: String,
    pub(crate) context: String,
    pub(crate) first_line: i64,
    pub(crate) last_line: i64,
    pub(crate) kind: PageKind,
    pub(crate) engine: NoteEngine,
    pub(crate) only_reads: Option<bool>,
    pub(crate) licensed: bool,
    pub(crate) area: MemoryChoice,
    pub(crate) text: String,
}

const PART_COLUMNS: &str = "c.id, jsonb_build_object('source', substr(d.uri, 9), \
    'title', d.title, 'area', d.metadata->'area', 'page', d.metadata->'page', \
    'part', c.metadata, 'text', c.content)";

fn part(value: &serde_json::Value) -> Option<FoundPart> {
    let (page, part) = (&value["page"], &value["part"]);
    let text = |v: &serde_json::Value| v.as_str().map(str::to_string);
    Some(FoundPart {
        source: text(&value["source"])?,
        title: text(&value["title"])?,
        // The stored text starts with what it is about.
        text: text(&value["text"])?
            .get(usize::try_from(part["before"].as_u64()?).ok()?..)?
            .to_string(),
        context: text(&part["context"])?,
        first_line: part["first_line"].as_i64()?,
        last_line: part["last_line"].as_i64()?,
        kind: serde_json::from_value(page["kind"].clone()).ok()?,
        engine: serde_json::from_value(page["engine"].clone()).ok()?,
        only_reads: page["only_reads"].as_bool(),
        licensed: page["licensed"].as_bool().unwrap_or(false),
        area: serde_json::from_value(value["area"].clone()).ok()?,
    })
}

/// Words that say nothing about the subject. PostgreSQL does not weigh words by how rare they are.
const COMMON_WORDS: &[&str] = &[
    "about", "and", "are", "can", "che", "come", "con", "cosa", "dal", "dalla", "dei", "del",
    "della", "delle", "does", "for", "from", "gli", "hanno", "has", "have", "how", "nel", "nella",
    "not", "per", "perché", "quale", "quali", "quando", "show", "sono", "that", "the", "this",
    "una", "uno", "what", "when", "where", "which", "why", "with",
];

/// Words of a question joined with "or": one that misses a word can still be the right one.
fn any_word(query: &str) -> String {
    let mut words: Vec<String> = query
        .split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
        .map(str::to_lowercase)
        .filter(|w| w.chars().count() > 2 && !COMMON_WORDS.contains(&w.as_str()))
        .take(24)
        .map(|w| format!("'{w}'"))
        .collect();
    words.dedup();
    words.join(" | ")
}

/// Vectors of several texts, in their order.
async fn embed(router: &ModelRouter, model: &str, texts: &[String]) -> Option<Vec<String>> {
    let answer = router
        .route_embeddings(&EmbeddingsRequest {
            model: model.to_string(),
            input: serde_json::json!(texts),
        })
        .await
        .ok()?;
    let vectors: Vec<String> = answer["data"]
        .as_array()?
        .iter()
        .filter_map(|item| item["embedding"].as_array())
        .filter(|v| v.len() == DIMENSIONS && v.iter().all(serde_json::Value::is_number))
        .map(|v| serde_json::Value::from(v.clone()).to_string())
        .collect();
    (vectors.len() == texts.len()).then_some(vectors)
}

/// What a search found, the best first.
#[derive(Debug, Serialize)]
pub(crate) struct Found {
    pub(crate) parts: Vec<FoundPart>,
    /// The closest parts of documents that the first ones name, or that name them.
    pub(crate) linked: Vec<FoundPart>,
    /// Meaning was searched. Without it only titles and words were.
    pub(crate) by_meaning: bool,
    /// Nothing came close to the question, so these parts are probably about something else.
    pub(crate) far: bool,
}

/// Parts that `choice` may read, by meaning and words, or by title and words without a model.
pub(crate) async fn search_library(
    pg: &PgStore,
    router: &ModelRouter,
    choice: MemoryChoice,
    query: &str,
    engine: Option<NoteEngine>,
    limit: usize,
) -> Result<Found, String> {
    if !pg.is_configured() {
        return Err("the library needs PostgreSQL".to_string());
    }
    let engine = engine
        .filter(|e| *e != NoteEngine::Any)
        .and_then(|e| serde_json::to_value(e).ok())
        .and_then(|e| e.as_str().map(str::to_string));
    let only = "d.uri LIKE 'library:%' \
         AND ($1::text IS NULL OR d.metadata->'page'->>'engine' IN ($1, 'any'))";

    let by_words = pg
        .rows_in(
            choice,
            "search the library by words",
            &format!(
                "SELECT {PART_COLUMNS} FROM knowledge.chunks c \
                 JOIN knowledge.documents d ON d.id = c.document_id \
                 WHERE {only} AND c.content_tsv @@ $2::text::tsquery \
                 ORDER BY ts_rank_cd(c.content_tsv, $2::text::tsquery, 1) DESC, c.id LIMIT $3"
            ),
            &[&engine, &any_word(query), &NEAREST],
        )
        .await?;
    let mut by_meaning = Vec::new();
    let mut meaning = None;
    let mut far = false;
    if let Some(model) = router.embedding_model() {
        let vector = embed(router, &model, &[query.to_string()]).await;
        if let Some(vector) = vector.as_ref().and_then(|v| v.first()) {
            by_meaning = pg
                .rows_in(
                    choice,
                    "search the library by meaning",
                    &format!(
                        "SELECT {PART_COLUMNS}, 1 - (c.embedding <=> $3::text::halfvec) \
                         FROM knowledge.chunks c \
                         JOIN knowledge.documents d ON d.id = c.document_id \
                         WHERE {only} AND c.model_id = $2 AND c.embedding IS NOT NULL \
                         ORDER BY c.embedding <=> $3::text::halfvec LIMIT $4"
                    ),
                    &[&engine, &model, vector, &NEAREST],
                )
                .await?;
            let nearest = by_meaning.first().map(|row| row.get::<_, f64>(2));
            far = model.contains(MEASURED_MODEL) && nearest.is_some_and(|n| n < FAR_BELOW);
            meaning = Some((model, vector.clone()));
        }
    }
    // The stored text holds the title, so meaning covers it. Words alone would prefer a file that
    // mentions the subject often to the one named after it.
    let mut by_title = Vec::new();
    if by_meaning.is_empty() {
        by_title = pg
            .rows_in(
                choice,
                "search the library by title",
                &format!(
                    "SELECT {PART_COLUMNS} FROM knowledge.documents d \
                     JOIN knowledge.chunks c ON c.document_id = d.id AND c.chunk_index = 0 \
                     CROSS JOIN LATERAL to_tsvector('simple', \
                       d.title || ' ' || translate(substr(d.uri, 9), '/_-.', '    ')) AS name \
                     WHERE {only} AND name @@ $2::text::tsquery \
                     ORDER BY ts_rank(name, $2::text::tsquery) DESC, c.id LIMIT $3"
                ),
                &[&engine, &any_word(query), &NEAREST],
            )
            .await?;
    }

    let mut ranked: HashMap<uuid::Uuid, (f64, FoundPart)> = HashMap::new();
    for (weight, rows) in [
        (WORDS_WEIGHT, &by_words),
        (1.0, &by_meaning),
        (1.0, &by_title),
    ] {
        for (i, row) in rows.iter().enumerate() {
            let Some(found) = part(&row.get(1)) else {
                continue;
            };
            ranked.entry(row.get(0)).or_insert((0.0, found)).0 +=
                weight / (RANK_SMOOTHING + i as f64 + 1.0);
        }
    }
    let mut ranked: Vec<(f64, FoundPart)> = ranked.into_values().collect();
    ranked.sort_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then_with(|| (&a.1.source, a.1.first_line).cmp(&(&b.1.source, b.1.first_line)))
    });
    let mut per_file: HashMap<String, usize> = HashMap::new();
    let mut parts = Vec::new();
    for (_, part) in ranked {
        let count = per_file.entry(part.source.clone()).or_default();
        *count += 1;
        if *count <= MAX_PARTS_PER_FILE && parts.len() < limit {
            parts.push(part);
        }
    }
    let linked = match &meaning {
        Some((model, vector)) if !far => {
            linked_parts(pg, choice, &parts, model, vector, &engine).await?
        }
        _ => Vec::new(),
    };
    Ok(Found {
        parts,
        linked,
        by_meaning: !by_meaning.is_empty(),
        far,
    })
}

async fn linked_parts(
    pg: &PgStore,
    choice: MemoryChoice,
    parts: &[FoundPart],
    model: &str,
    vector: &str,
    engine: &Option<String>,
) -> Result<Vec<FoundPart>, String> {
    let mut found: Vec<String> = Vec::new();
    for part in parts {
        let uri = format!("library:{}", part.source);
        if !found.contains(&uri) {
            found.push(uri);
        }
    }
    let first = &found[..found.len().min(LINKS_OF_FIRST)];
    let rows = pg
        .rows_in(
            choice,
            "search linked documents",
            &format!(
                "WITH first AS (SELECT id FROM knowledge.documents WHERE uri = ANY($1)), \
                 near AS (SELECT to_id AS id FROM knowledge.links \
                     WHERE from_id IN (SELECT id FROM first) AND to_id IS NOT NULL \
                   UNION SELECT from_id FROM knowledge.links \
                     WHERE to_id IN (SELECT id FROM first)) \
                 SELECT best.id, best.part FROM near \
                 JOIN knowledge.documents d ON d.id = near.id AND d.uri <> ALL($2) \
                   AND ($3::text IS NULL OR d.metadata->'page'->>'engine' IN ($3, 'any')) \
                 CROSS JOIN LATERAL (SELECT {PART_COLUMNS} AS part, \
                     c.embedding <=> $5::text::halfvec AS distance \
                   FROM knowledge.chunks c \
                   WHERE c.document_id = d.id AND c.model_id = $4 AND c.embedding IS NOT NULL \
                   ORDER BY distance LIMIT 1) AS best \
                 ORDER BY best.distance LIMIT $6"
            ),
            &[&first, &found, engine, &model, &vector, &MAX_LINKED],
        )
        .await?;
    Ok(rows.iter().filter_map(|row| part(&row.get(1))).collect())
}

/// A whole file as it was read, up to a limit.
pub(crate) async fn read_source(
    pg: &PgStore,
    choice: MemoryChoice,
    source: &str,
) -> Result<serde_json::Value, String> {
    let rows = pg
        .rows_in(
            choice,
            "read from the library",
            &format!(
                "SELECT {PART_COLUMNS} FROM knowledge.chunks c \
                 JOIN knowledge.documents d ON d.id = c.document_id \
                 WHERE d.uri = $1 ORDER BY c.chunk_index"
            ),
            &[&format!("library:{source}")],
        )
        .await?;
    let parts: Vec<FoundPart> = rows.iter().filter_map(|row| part(&row.get(1))).collect();
    let first = parts
        .first()
        .ok_or_else(|| format!("'{source}' is not in the library"))?;
    let text: Vec<&str> = parts.iter().map(|p| p.text.as_str()).collect();
    let text = text.join("\n");
    Ok(serde_json::json!({
        "source": first.source,
        "title": first.title,
        "kind": first.kind,
        "engine": first.engine,
        "only_reads": first.only_reads,
        "licensed": first.licensed,
        "cut": text.chars().count() > MAX_READ_CHARS,
        "text": text.chars().take(MAX_READ_CHARS).collect::<String>(),
    }))
}

impl PgStore {
    async fn save_page(&self, folder: &Folder, file: &ScannedFile) -> Result<(), String> {
        let page = &file.page;
        let name = file.path.rsplit('/').next().unwrap_or_default();
        let parts: Vec<serde_json::Value> = page
            .parts
            .iter()
            .enumerate()
            .map(|(i, part)| {
                // What the part is about goes in front of it, for the sake of the search.
                let mut before = format!("{name} | {}\n", part.context);
                if i > 0 && !page.purpose.is_empty() {
                    before = format!("{before}{}\n", page.purpose);
                }
                serde_json::json!({
                    "content": format!("{before}{}", part.text),
                    "metadata": {
                        "context": part.context, "before": before.len(),
                        "first_line": part.first_line, "last_line": part.last_line
                    }
                })
            })
            .collect();
        let parts = serde_json::Value::from(parts);
        let metadata = serde_json::json!({
            "area": folder.area,
            "page": {
                "kind": page.kind, "engine": page.engine,
                "only_reads": page.only_reads, "licensed": page.licensed
            },
        });
        // If the second statement fails, the file is missing until the next reading adds it.
        self.rows_in(
            MemoryChoice::All,
            "save library file",
            "DELETE FROM knowledge.documents WHERE uri = $1",
            &[&uri(&folder.name, &file.path)],
        )
        .await?;
        self.rows_in(
            folder.area,
            "save library file",
            "WITH document AS ( \
               INSERT INTO knowledge.documents (uri, title, content_sha256, trust, metadata) \
               VALUES ($1, $2, $3, 'internal', $4) RETURNING id) \
             INSERT INTO knowledge.chunks (document_id, chunk_index, content, metadata) \
             SELECT document.id, p.i - 1, p.part->>'content', p.part->'metadata' \
             FROM document, jsonb_array_elements($5) WITH ORDINALITY AS p(part, i)",
            &[
                &uri(&folder.name, &file.path),
                &page.title,
                &file.fingerprint,
                &metadata,
                &parts,
            ],
        )
        .await
        .map(|_| ())
    }
}

impl NeroControlPlane {
    /// Reads the folders again, and gives vectors to what has none.
    pub(crate) async fn refresh_library(&self) -> Result<(), String> {
        let Ok(_working) = self.library.working.try_lock() else {
            return Err("the library is being read already".to_string());
        };
        if !self.pg.is_configured() || self.library.setting_error.is_some() {
            return Ok(());
        }
        for folder in &self.library.folders {
            let root = folder.path.clone();
            let scanned = tokio::task::spawn_blocking(move || scan(&root))
                .await
                .map_err(|e| e.to_string())?;
            let state = match scanned {
                Ok(files) => FolderState {
                    files: files.len(),
                    read_at: Some(Timestamp::now()),
                    error: self.store_folder(folder, &files).await.err(),
                },
                Err(error) => FolderState {
                    error: Some(error),
                    ..FolderState::default()
                },
            };
            self.library.note_state(&folder.name, state);
        }
        self.forget_removed_folders().await?;
        let linked = self.pg.link_library().await;
        self.embed_library().await?;
        self.copy_to_qdrant().await?;
        linked
    }

    async fn store_folder(&self, folder: &Folder, files: &[ScannedFile]) -> Result<(), String> {
        // An empty folder is more often a disk that is not there than a wish to forget it all.
        if files.is_empty() {
            return Err("has no script or procedure; what was stored stays".to_string());
        }
        let area = serde_json::to_value(folder.area).map_err(|e| e.to_string())?;
        let stored: HashMap<String, (String, bool)> = self
            .pg
            .rows_in(
                MemoryChoice::All,
                "list the library",
                "SELECT uri, content_sha256, metadata->'area' = $2 FROM knowledge.documents \
                 WHERE starts_with(uri, $1)",
                &[&uri(&folder.name, ""), &area],
            )
            .await?
            .iter()
            .map(|row| (row.get(0), (row.get(1), row.get(2))))
            .collect();
        for file in files {
            let known = stored.get(&uri(&folder.name, &file.path));
            if known.is_none_or(|(sha, same_area)| *sha != file.fingerprint || !same_area) {
                self.pg.save_page(folder, file).await?;
            }
        }
        let present: Vec<String> = files.iter().map(|f| uri(&folder.name, &f.path)).collect();
        self.pg
            .rows_in(
                MemoryChoice::All,
                "forget deleted files",
                "DELETE FROM knowledge.documents WHERE starts_with(uri, $1) AND uri <> ALL($2)",
                &[&uri(&folder.name, ""), &present],
            )
            .await
            .map(|_| ())
    }

    /// A folder that is no longer in the setting leaves the memory.
    async fn forget_removed_folders(&self) -> Result<(), String> {
        let names: Vec<&str> = self
            .library
            .folders
            .iter()
            .map(|f| f.name.as_str())
            .collect();
        self.pg
            .rows_in(
                MemoryChoice::All,
                "forget removed folders",
                "DELETE FROM knowledge.documents WHERE uri LIKE 'library:%' \
                 AND split_part(substr(uri, 9), '/', 1) <> ALL($1)",
                &[&names],
            )
            .await
            .map(|_| ())
    }

    async fn embed_library(&self) -> Result<(), String> {
        let Some(model) = self.router.embedding_model() else {
            return Ok(());
        };
        while !self.gateway.kill_switch_enabled() {
            let missing = self
                .pg
                .rows_in(
                    MemoryChoice::All,
                    "find parts without a vector",
                    "SELECT c.id, c.content FROM knowledge.chunks c \
                     JOIN knowledge.documents d ON d.id = c.document_id \
                     WHERE d.uri LIKE 'library:%' \
                       AND (c.embedding IS NULL OR c.model_id <> $1) LIMIT $2",
                    &[&model, &EMBED_BATCH],
                )
                .await?;
            if missing.is_empty() {
                break;
            }
            let ids: Vec<uuid::Uuid> = missing.iter().map(|row| row.get(0)).collect();
            let texts: Vec<String> = missing.iter().map(|row| row.get(1)).collect();
            // The model is off: the next round goes on from here.
            let Some(vectors) = embed(&self.router, &model, &texts).await else {
                break;
            };
            self.pg
                .rows_in(
                    MemoryChoice::All,
                    "save vectors",
                    "UPDATE knowledge.chunks c SET embedding = v.vector::halfvec, model_id = $1, \
                       metadata = c.metadata - 'copied' \
                     FROM unnest($2::uuid[], $3::text[]) AS v(id, vector) WHERE c.id = v.id",
                    &[&model, &ids, &vectors],
                )
                .await?;
        }
        Ok(())
    }

    async fn copy_to_qdrant(&self) -> Result<(), String> {
        if !self.observability.has_qdrant() {
            return Ok(());
        }
        let documents: Vec<String> = self
            .pg
            .rows_in(
                MemoryChoice::All,
                "list library documents",
                "SELECT id::text FROM knowledge.documents WHERE uri LIKE 'library:%'",
                &[],
            )
            .await?
            .iter()
            .map(|row| row.get(0))
            .collect();
        let cleaned = self.observability.keep_only_documents(&documents).await;
        // Without a library, a Qdrant that is not running is no fault.
        if documents.is_empty() {
            return Ok(());
        }
        cleaned?;
        loop {
            let rows = self
                .pg
                .rows_in(
                    MemoryChoice::All,
                    "find parts to copy",
                    "SELECT c.id, jsonb_build_object('id', c.id, 'vector', c.embedding::text::jsonb, \
                       'payload', jsonb_build_object('document', d.id, 'area', d.metadata->'area', \
                         'source', substr(d.uri, 9), 'title', d.title, 'text', c.content, \
                         'model', c.model_id) \
                         || (d.metadata->'page') || (c.metadata - 'copied')) \
                     FROM knowledge.chunks c JOIN knowledge.documents d ON d.id = c.document_id \
                     WHERE d.uri LIKE 'library:%' AND c.embedding IS NOT NULL \
                       AND NOT c.metadata ? 'copied' LIMIT 100",
                    &[],
                )
                .await?;
            if rows.is_empty() {
                return Ok(());
            }
            let points: Vec<serde_json::Value> = rows.iter().map(|row| row.get(1)).collect();
            self.observability.copy_points(&points).await?;
            let ids: Vec<uuid::Uuid> = rows.iter().map(|row| row.get(0)).collect();
            self.pg
                .rows_in(
                    MemoryChoice::All,
                    "note copied parts",
                    "UPDATE knowledge.chunks \
                     SET metadata = metadata || '{\"copied\": true}' WHERE id = ANY($1)",
                    &[&ids],
                )
                .await?;
        }
    }

    pub fn spawn_library_reader(self: &Arc<Self>) {
        let cp = Arc::clone(self);
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(SCAN_EVERY);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                ticker.tick().await;
                let refreshed = cp.refresh_library().await;
                let _ = cp.pg.record_write("library.refresh", refreshed);
            }
        });
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct LibraryView {
    folders: Vec<FolderView>,
    error: Option<String>,
}

#[derive(Debug, Serialize)]
struct FolderView {
    name: String,
    area: MemoryChoice,
    parts: i64,
    with_vector: i64,
    #[serde(flatten)]
    state: FolderState,
}

pub(crate) async fn view_library(
    State(st): State<Arc<NeroControlPlane>>,
) -> Result<Json<LibraryView>, ApiError> {
    let mut counts: HashMap<String, (i64, i64)> = HashMap::new();
    if st.pg.is_configured() && !st.library.folders.is_empty() {
        let rows = st
            .pg
            .rows_in(
                MemoryChoice::All,
                "count the library",
                "SELECT split_part(substr(d.uri, 9), '/', 1), count(*), count(c.embedding) \
                 FROM knowledge.documents d JOIN knowledge.chunks c ON c.document_id = d.id \
                 WHERE d.uri LIKE 'library:%' GROUP BY 1",
                &[],
            )
            .await
            .map_err(|e| (StatusCode::SERVICE_UNAVAILABLE, e))?;
        counts = rows
            .iter()
            .map(|row| (row.get(0), (row.get(1), row.get(2))))
            .collect();
    }
    let states = st
        .library
        .states
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    Ok(Json(LibraryView {
        folders: st
            .library
            .folders
            .iter()
            .map(|folder| {
                let (parts, with_vector) = counts.get(&folder.name).copied().unwrap_or_default();
                FolderView {
                    name: folder.name.clone(),
                    area: folder.area,
                    parts,
                    with_vector,
                    state: states.get(&folder.name).cloned().unwrap_or_default(),
                }
            })
            .collect(),
        error: st.library.setting_error.clone(),
    }))
}

#[derive(Debug, Deserialize)]
pub(crate) struct LibraryQuery {
    q: String,
    engine: Option<NoteEngine>,
    memory_area: Option<MemoryChoice>,
}

pub(crate) async fn search(
    State(st): State<Arc<NeroControlPlane>>,
    Query(query): Query<LibraryQuery>,
) -> Result<Json<Found>, ApiError> {
    let text: String = query.q.chars().take(500).collect();
    if text.trim().is_empty() {
        return Err((StatusCode::UNPROCESSABLE_ENTITY, "q is empty".to_string()));
    }
    let choice = st.memory_choice_for(query.memory_area, None).await?;
    search_library(&st.pg, &st.router, choice, &text, query.engine, 10)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::SERVICE_UNAVAILABLE, e))
}

/// Starts a new reading and answers at once: vectors for a large folder take a while.
pub(crate) async fn refresh(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    require_admin(&st, &headers)?;
    if st.library.working.try_lock().is_err() {
        return Err((
            StatusCode::CONFLICT,
            "the library is being read already".to_string(),
        ));
    }
    tokio::spawn(async move {
        let refreshed = st.refresh_library().await;
        let _ = st.pg.record_write("library.refresh", refreshed);
    });
    Ok(StatusCode::ACCEPTED)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setting_names_folders_and_their_area() {
        let folders =
            folders_from("oracle:work=/l/oracle, diary:personal=/l/diary").expect("folders");
        assert_eq!(folders.len(), 2);
        assert_eq!(
            (folders[0].area, folders[1].area),
            (MemoryChoice::Work, MemoryChoice::Personal)
        );
        for wrong in [
            "oracle",
            "oracle=/x",
            "oracle:work=relative",
            "a:secret=/x",
            "a:work=/x,a:work=/y",
            "a/b:work=/x",
        ] {
            assert!(folders_from(wrong).is_err(), "{wrong}");
        }
        assert!(folders_from("").expect("none").is_empty());
    }

    #[test]
    fn a_question_cannot_change_the_word_search() {
        assert_eq!(
            any_word("Why ORA-01555 & v$undostat'); DROP?"),
            "'ora' | '01555' | 'v$undostat' | 'drop'"
        );
        assert_eq!(any_word("a & !"), "");
    }

    #[test]
    fn a_scan_skips_hidden_files_links_and_pictures() {
        let root = std::env::temp_dir().join(format!("nero-library-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("sub/.git")).expect("folders");
        for (path, text) in [
            ("a.sql", "SELECT 1 FROM dual;"),
            ("sub/b.md", "# Title\ntext"),
            ("sub/.git/c.md", "# no"),
            ("d.png", "no"),
        ] {
            std::fs::write(root.join(path), text).expect("file");
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink("/etc", root.join("link")).expect("link");
        let mut paths: Vec<String> = scan(&root)
            .expect("scan")
            .into_iter()
            .map(|f| f.path)
            .collect();
        paths.sort();
        assert_eq!(paths, ["a.sql", "sub/b.md"]);
        assert!(scan(&root.join("missing")).is_err());
        std::fs::remove_dir_all(&root).expect("clean");
    }

    /// `NERO_DATABASE_URL=... cargo test -p nero-control-plane library -- --ignored`
    #[tokio::test]
    #[ignore = "needs PostgreSQL with the migrations applied"]
    async fn files_are_stored_found_changed_and_forgotten() {
        use crate::{GpuResourceManager, ToolGateway};
        let root = std::env::temp_dir().join(format!("nero-library-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).expect("folder");
        let write = |name: &str, text: &str| std::fs::write(root.join(name), text).expect("file");
        write(
            "zebra.sql",
            "-- Zebras that wait\nSELECT sid FROM v$session;",
        );
        write(
            "quagga.md",
            "# Quagga\n## Move\nALTER USER q IDENTIFIED BY Abc123;",
        );
        let mut st = NeroControlPlane::new(
            Arc::new(ToolGateway::new()),
            Arc::new(GpuResourceManager::for_rtx_5070_ti(true)),
            Arc::new(ModelRouter::new(3, Duration::from_secs(5))),
        );
        assert!(st.pg.is_configured(), "NERO_DATABASE_URL");
        let setting = format!("livetest:work={}", root.display());
        st.library.folders = folders_from(&setting).expect("setting");
        let find = async |st: &NeroControlPlane, query: &str, engine| {
            search_library(&st.pg, &st.router, MemoryChoice::Work, query, engine, 5)
                .await
                .expect("search")
                .parts
        };

        st.refresh_library().await.expect("first reading");
        let zebra = find(&st, "the waiting zebras", None).await;
        assert_eq!(zebra[0].source, "livetest/zebra.sql");
        assert!(zebra[0].text.starts_with("-- Zebras"), "{}", zebra[0].text);
        assert_eq!((zebra[0].only_reads, zebra[0].first_line), (Some(true), 1));
        let on_postgresql = find(&st, "zebras", Some(NoteEngine::Postgresql)).await;
        assert!(on_postgresql.is_empty());
        let quagga = read_source(&st.pg, MemoryChoice::Work, "livetest/quagga.md")
            .await
            .expect("file");
        let text = quagga["text"].as_str().expect("text");
        assert!(text.contains("IDENTIFIED BY ***"), "{text}");

        write("zebra.sql", "-- Zebras that wait\nDROP TABLE zebra;");
        std::fs::remove_file(root.join("quagga.md")).expect("remove");
        st.refresh_library().await.expect("second reading");
        assert_eq!(find(&st, "zebras", None).await[0].only_reads, Some(false));
        assert!(find(&st, "quagga", None).await.is_empty());

        // A folder that becomes personal is stored again, and work no longer finds it.
        let setting = format!("livetest:personal={}", root.display());
        st.library.folders = folders_from(&setting).expect("setting");
        st.refresh_library().await.expect("reading as personal");
        assert!(find(&st, "zebras", None).await.is_empty());
        let personal = MemoryChoice::Personal;
        let found = search_library(&st.pg, &st.router, personal, "zebras", None, 5).await;
        assert_eq!(found.expect("search").parts.len(), 1);
        let hidden = read_source(&st.pg, MemoryChoice::Work, "livetest/zebra.sql").await;
        assert!(hidden.is_err());
        st.library.folders[0].area = MemoryChoice::Work;
        st.refresh_library().await.expect("reading as work");

        // The disk is gone: what was read stays. The folder is gone from the setting: it goes.
        std::fs::remove_dir_all(&root).expect("clean");
        st.refresh_library().await.expect("third reading");
        assert_eq!(find(&st, "zebras", None).await.len(), 1);
        st.library.folders.clear();
        st.refresh_library().await.expect("fourth reading");
        assert!(find(&st, "zebras", None).await.is_empty());
    }
}
