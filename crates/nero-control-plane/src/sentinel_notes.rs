//! Repair notes: the operator's own, and the search by code, by word and by meaning.

use crate::pg_store::PgStore;
use crate::sentinel_inventory::{require_admin, ApiError};
use crate::NeroControlPlane;
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use nero_contracts::MemoryChoice;
use nero_harness::compute_descriptor_sha256;
use nero_model_router::{EmbeddingsRequest, ModelRouter};
use nero_sentinel::notes::{Note, NoteBook, NoteEngine, NoteError};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

const DIMENSIONS: usize = 1024;
/// Usual constant of reciprocal rank fusion: how fast lower ranks lose weight.
const RANK_SMOOTHING: f64 = 60.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FoundBy {
    Code,
    Words,
    Meaning,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct FoundNote {
    #[serde(flatten)]
    pub(crate) note: Note,
    pub(crate) found_by: FoundBy,
}

#[derive(Debug, Serialize)]
pub(crate) struct NoteList {
    notes: Vec<FoundNote>,
    /// False when no embedding model or no PostgreSQL answers: codes and words only.
    by_meaning: bool,
}

/// Notes about `query`, the best first: the ones that name its error code, then the ones close
/// to it by words and by meaning. The second value tells whether meaning was searched.
pub(crate) async fn search_notes(
    book: &NoteBook,
    pg: &PgStore,
    router: &ModelRouter,
    query: &str,
    engine: Option<NoteEngine>,
    limit: usize,
) -> (Vec<FoundNote>, bool) {
    let mut found: Vec<FoundNote> = book
        .by_code(query, engine)
        .into_iter()
        .map(|note| FoundNote {
            note,
            found_by: FoundBy::Code,
        })
        .collect();

    let words = book.by_words(query, engine);
    let nearest = match embed(router, query).await {
        Some((model, vector)) => pg.nearest_notes(&model, &vector).await.ok(),
        None => None,
    };
    let by_meaning = nearest.is_some();
    let rank = |position: usize| 1.0 / (RANK_SMOOTHING + position as f64 + 1.0);
    let mut score: HashMap<String, f64> = HashMap::new();
    for (i, note) in words.iter().enumerate() {
        *score.entry(note.name.clone()).or_default() += rank(i);
    }
    for (i, name) in nearest.unwrap_or_default().into_iter().enumerate() {
        *score.entry(name).or_default() += rank(i);
    }
    let mut ranked: Vec<(String, f64)> = score.into_iter().collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    for (name, _) in ranked {
        if found.iter().any(|f| f.note.name == name) {
            continue;
        }
        // The engine was not part of the search by meaning.
        let Some(note) = book.get(&name).filter(|n| n.engine.covers(engine)) else {
            continue;
        };
        let found_by = if words.iter().any(|w| w.name == name) {
            FoundBy::Words
        } else {
            FoundBy::Meaning
        };
        found.push(FoundNote { note, found_by });
    }
    found.truncate(limit);
    (found, by_meaning)
}

/// The vector of a text, with the model that made it. Vectors of two models cannot be compared.
async fn embed(router: &ModelRouter, text: &str) -> Option<(String, String)> {
    let model = router.embedding_model()?;
    let answer = router
        .route_embeddings(&EmbeddingsRequest {
            model: model.clone(),
            input: serde_json::Value::String(text.to_string()),
        })
        .await
        .ok()?;
    let vector = answer["data"][0]["embedding"].as_array()?;
    let usable = vector.len() == DIMENSIONS && vector.iter().all(serde_json::Value::is_number);
    usable.then(|| (model, serde_json::Value::from(vector.clone()).to_string()))
}

fn fingerprint(note: &Note) -> String {
    compute_descriptor_sha256(&serde_json::json!(note))
}

fn uri(name: &str) -> String {
    format!("note:{name}")
}

impl PgStore {
    async fn save_note(&self, note: &Note) -> Result<(), String> {
        if !self.is_configured() {
            return Ok(());
        }
        let json = serde_json::to_value(note).map_err(|e| e.to_string())?;
        let trust = if note.builtin { "verified" } else { "user" };
        self.rows_in(
            MemoryChoice::Work,
            "save note",
            "WITH document AS ( \
               INSERT INTO knowledge.documents (uri, title, content_sha256, trust, metadata) \
               VALUES ($1, $2, $3, $4, jsonb_build_object('note', $5::jsonb, 'area', 'work')) \
               ON CONFLICT (uri) DO UPDATE SET title = EXCLUDED.title, trust = EXCLUDED.trust, \
                 content_sha256 = EXCLUDED.content_sha256, metadata = EXCLUDED.metadata, \
                 ingested_at = now() \
               RETURNING id) \
             INSERT INTO knowledge.chunks (document_id, chunk_index, content) \
             SELECT id, 0, $6 FROM document \
             ON CONFLICT (document_id, chunk_index) DO UPDATE \
               SET content = EXCLUDED.content, embedding = NULL",
            &[
                &uri(&note.name),
                &note.title,
                &fingerprint(note),
                &trust,
                &json,
                &note.search_text(),
            ],
        )
        .await
        .map(|_| ())
    }

    async fn delete_note(&self, name: &str) -> Result<(), String> {
        if !self.is_configured() {
            return Ok(());
        }
        self.rows_in(
            MemoryChoice::Work,
            "delete note",
            "DELETE FROM knowledge.documents WHERE uri = $1",
            &[&uri(name)],
        )
        .await
        .map(|_| ())
    }

    pub(crate) async fn load_own_notes(&self) -> Result<Vec<Note>, String> {
        if !self.is_configured() {
            return Ok(Vec::new());
        }
        let rows = self
            .rows_in(
                MemoryChoice::Work,
                "load notes",
                "SELECT metadata->'note' FROM knowledge.documents \
                 WHERE uri LIKE 'note:%' AND metadata->'note'->>'builtin' = 'false' ORDER BY uri",
                &[],
            )
            .await?;
        Ok(rows
            .iter()
            .filter_map(|row| {
                serde_json::from_value(row.get(0))
                    .map_err(|e| eprintln!("[pg_store] note skipped: {e}"))
                    .ok()
            })
            .collect())
    }

    /// Names of the notes nearest to a vector, the nearest first.
    async fn nearest_notes(&self, model: &str, vector: &str) -> Result<Vec<String>, String> {
        let rows = self
            .rows_in(
                MemoryChoice::Work,
                "search notes",
                "SELECT substr(d.uri, 6) FROM knowledge.chunks c \
                 JOIN knowledge.documents d ON d.id = c.document_id \
                 WHERE d.uri LIKE 'note:%' AND c.model_id = $1 AND c.embedding IS NOT NULL \
                 ORDER BY c.embedding <=> $2::text::halfvec LIMIT 10",
                &[&model, &vector],
            )
            .await?;
        if rows.is_empty() {
            return Err("no note has a vector of this model yet".to_string());
        }
        Ok(rows.iter().map(|row| row.get(0)).collect())
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct NoteQuery {
    q: Option<String>,
    engine: Option<NoteEngine>,
}

pub(crate) async fn list_notes(
    State(st): State<Arc<NeroControlPlane>>,
    Query(query): Query<NoteQuery>,
) -> Json<NoteList> {
    let text: String = query.q.unwrap_or_default().chars().take(500).collect();
    if text.trim().is_empty() {
        let mut notes = st.sentinel.notes.list();
        notes.retain(|n| n.engine.covers(query.engine));
        notes.sort_by(|a, b| (a.builtin, &a.title).cmp(&(b.builtin, &b.title)));
        return Json(NoteList {
            notes: notes
                .into_iter()
                .map(|note| FoundNote {
                    note,
                    found_by: FoundBy::Words,
                })
                .collect(),
            by_meaning: false,
        });
    }
    let (notes, by_meaning) = search_notes(
        &st.sentinel.notes,
        &st.pg,
        &st.router,
        &text,
        query.engine,
        10,
    )
    .await;
    Json(NoteList { notes, by_meaning })
}

fn refused(error: NoteError) -> ApiError {
    let status = match error {
        NoteError::NotFound(_) => StatusCode::NOT_FOUND,
        NoteError::Builtin(_) => StatusCode::CONFLICT,
        _ => StatusCode::UNPROCESSABLE_ENTITY,
    };
    (status, error.to_string())
}

pub(crate) async fn put_note(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Json(note): Json<Note>,
) -> Result<StatusCode, ApiError> {
    require_admin(&st, &headers)?;
    st.save_note(note).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn delete_note(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> Result<StatusCode, ApiError> {
    require_admin(&st, &headers)?;
    let _changes = st.inventory_lock.lock().await;
    st.sentinel.notes.removable(&name).map_err(refused)?;
    st.pg
        .record_write("notes.delete", st.pg.delete_note(&name).await)
        .map_err(|e| (StatusCode::SERVICE_UNAVAILABLE, e))?;
    st.sentinel.notes.remove(&name).map_err(refused)?;
    Ok(StatusCode::NO_CONTENT)
}

impl NeroControlPlane {
    /// Stores a note of the operator. Its vector follows at the next round of checks.
    pub(crate) async fn save_note(&self, mut note: Note) -> Result<(), ApiError> {
        note.builtin = false;
        let _changes = self.inventory_lock.lock().await;
        self.sentinel.notes.accepts(&note).map_err(refused)?;
        self.pg
            .record_write("notes.save", self.pg.save_note(&note).await)
            .map_err(|e| (StatusCode::SERVICE_UNAVAILABLE, e))?;
        self.sentinel.notes.put(note).map_err(refused)
    }

    /// Brings the stored notes in line with this version of the program, and gives a vector to
    /// the ones that have none from the present model.
    pub(crate) async fn index_notes(&self) -> Result<(), String> {
        if !self.pg.is_configured() {
            return Ok(());
        }
        let stored: HashMap<String, String> = self
            .pg
            .rows_in(
                MemoryChoice::Work,
                "list notes",
                "SELECT uri, content_sha256 FROM knowledge.documents WHERE uri LIKE 'note:%'",
                &[],
            )
            .await?
            .iter()
            .map(|row| (row.get(0), row.get(1)))
            .collect();
        let notes = self.sentinel.notes.list();
        for note in notes.iter().filter(|n| n.builtin) {
            if stored.get(&uri(&note.name)) != Some(&fingerprint(note)) {
                self.pg.save_note(note).await?;
            }
        }
        let current: Vec<String> = notes.iter().map(|n| uri(&n.name)).collect();
        self.pg
            .rows_in(
                MemoryChoice::Work,
                "remove old notes",
                "DELETE FROM knowledge.documents WHERE uri LIKE 'note:%' \
                 AND metadata->'note'->>'builtin' = 'true' AND uri <> ALL($1)",
                &[&current],
            )
            .await?;

        let Some(model) = self.router.embedding_model() else {
            return Ok(());
        };
        let missing = self
            .pg
            .rows_in(
                MemoryChoice::Work,
                "find notes without a vector",
                "SELECT c.id, c.content FROM knowledge.chunks c \
                 JOIN knowledge.documents d ON d.id = c.document_id \
                 WHERE d.uri LIKE 'note:%' AND (c.embedding IS NULL OR c.model_id <> $1)",
                &[&model],
            )
            .await?;
        for row in &missing {
            let (id, content): (uuid::Uuid, String) = (row.get(0), row.get(1));
            // The model is off: the next round tries again.
            let Some((model, vector)) = embed(&self.router, &content).await else {
                break;
            };
            self.pg
                .rows_in(
                    MemoryChoice::Work,
                    "store the vector of a note",
                    "UPDATE knowledge.chunks SET embedding = $2::text::halfvec, model_id = $3 \
                     WHERE id = $1 AND content = $4",
                    &[&id, &vector, &model, &content],
                )
                .await?;
        }
        Ok(())
    }
}
