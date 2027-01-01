//! Links between the documents of the library, and the scripts that can run (ADR-0037).
//!
//! A script that only reads runs when the operator or the chat asks. One that changes something
//! waits for the operator's yes, which covers the exact statements and values shown with it.

use crate::approvals::{Approval, ApprovalDesk, Change};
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
use nero_harness::Asker;
use nero_sentinel::fleet::DbEngine;
use nero_sentinel::library::PageKind;
use nero_sentinel::links::{named_in, Directory};
use nero_sentinel::notes::NoteEngine;
use nero_sentinel::script_run::{self, BoundStatement, Table};
use nero_sentinel::script_values::{self, NotRun, Placeholder, Script};
use nero_sentinel::NeroSentinelEngine;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;
use std::sync::Arc;
use uuid::Uuid;

/// Goes up when the links of files that did not change must be read again.
const LINKS_VERSION: i64 = 1;
const READ_AT_ONCE: i64 = 200;
const MAX_TARGET: usize = 500;
/// Scripts that a script calls, and those that they call.
const CALL_DEPTH: i32 = 3;
const RUNS_SHOWN: i64 = 5;
/// What the library puts in place of a password (ADR-0035).
const HIDDEN: &str = "***";

/// A document's text as it was read, without what the library adds for the search.
const WHOLE_TEXT: &str = "SELECT string_agg( \
      repeat(E'\\n', greatest((c.metadata->>'first_line')::int - 1 - coalesce(p.last_line, 0), 0)) \
      || convert_from(substr(convert_to(c.content, 'UTF8'), (c.metadata->>'before')::int + 1), 'UTF8'), \
      E'\\n' ORDER BY c.chunk_index) AS text \
    FROM knowledge.chunks c \
    LEFT JOIN LATERAL (SELECT (b.metadata->>'last_line')::int AS last_line \
      FROM knowledge.chunks b \
      WHERE b.document_id = c.document_id AND b.chunk_index = c.chunk_index - 1) AS p ON true \
    WHERE c.document_id = d.id";

/// The folder of `folder/path`, and the path in it.
fn split(source: &str) -> (&str, &str) {
    source.split_once('/').unwrap_or(("", source))
}

impl PgStore {
    /// Reads the links of new and changed documents, and finds again where every link leads.
    pub(crate) async fn link_library(&self) -> Result<(), String> {
        loop {
            let rows = self
                .rows_in(
                    MemoryChoice::All,
                    "read links",
                    &format!(
                        "SELECT d.id, substr(d.uri, 9), t.text FROM knowledge.documents d \
                         LEFT JOIN LATERAL ({WHOLE_TEXT}) AS t ON true \
                         WHERE d.uri LIKE 'library:%' \
                           AND (d.metadata->>'linked')::bigint IS DISTINCT FROM $1 LIMIT $2"
                    ),
                    &[&LINKS_VERSION, &READ_AT_ONCE],
                )
                .await?;
            if rows.is_empty() {
                break;
            }
            let mut documents: Vec<Uuid> = Vec::new();
            let (mut from, mut targets) = (Vec::new(), Vec::new());
            for row in &rows {
                let id: Uuid = row.get(0);
                let source: String = row.get(1);
                let text: Option<String> = row.get(2);
                for target in named_in(split(&source).1, &text.unwrap_or_default()) {
                    if target.len() <= MAX_TARGET {
                        from.push(id);
                        targets.push(target);
                    }
                }
                documents.push(id);
            }
            self.rows_in(
                MemoryChoice::All,
                "save links",
                "WITH old AS (DELETE FROM knowledge.links WHERE from_id = ANY($1)), \
                 read AS (UPDATE knowledge.documents \
                   SET metadata = metadata || jsonb_build_object('linked', $4::bigint) \
                   WHERE id = ANY($1)) \
                 INSERT INTO knowledge.links (from_id, area, target) \
                 SELECT d.id, d.area, l.target FROM unnest($2::uuid[], $3::text[]) AS l(id, target) \
                 JOIN knowledge.documents d ON d.id = l.id \
                 ON CONFLICT (from_id, target) DO NOTHING",
                &[&documents, &from, &targets, &LINKS_VERSION],
            )
            .await?;
        }
        self.resolve_links().await
    }

    /// A link leads to a file of its own folder, or else to one of another folder of its area.
    async fn resolve_links(&self) -> Result<(), String> {
        let documents: Vec<(Uuid, String, String)> = self
            .rows_in(
                MemoryChoice::All,
                "list documents",
                "SELECT id, area, substr(uri, 9) FROM knowledge.documents \
                 WHERE uri LIKE 'library:%'",
                &[],
            )
            .await?
            .iter()
            .map(|row| (row.get(0), row.get(1), row.get(2)))
            .collect();
        let mut by_folder: HashMap<&str, HashMap<&str, Uuid>> = HashMap::new();
        let mut by_area: HashMap<&str, HashMap<&str, Uuid>> = HashMap::new();
        let mut places: HashMap<Uuid, (&str, &str)> = HashMap::new();
        for (id, area, source) in &documents {
            let (folder, path) = split(source);
            by_folder.entry(folder).or_default().insert(path, *id);
            by_area.entry(area).or_default().insert(source, *id);
            places.insert(*id, (area, source));
        }
        let directories = |groups: &HashMap<&str, HashMap<&str, Uuid>>| {
            groups
                .iter()
                .map(|(name, paths)| (name.to_string(), Directory::new(paths.keys().copied())))
                .collect::<HashMap<String, Directory>>()
        };
        let (in_folder, in_area) = (directories(&by_folder), directories(&by_area));
        let lead = |from: &Uuid, target: &str| -> Option<Uuid> {
            let (area, source) = places.get(from)?;
            let (folder, path) = split(source);
            let near = in_folder
                .get(folder)
                .and_then(|d| d.find(path, target))
                .and_then(|found| by_folder.get(folder)?.get(found));
            near.or_else(|| {
                let found = in_area.get(*area)?.find(source, target)?;
                by_area.get(area)?.get(found)
            })
            .copied()
            .filter(|to| to != from)
        };

        let links = self
            .rows_in(
                MemoryChoice::All,
                "list links",
                "SELECT from_id, target, to_id FROM knowledge.links",
                &[],
            )
            .await?;
        let (mut from, mut targets, mut to) = (Vec::new(), Vec::new(), Vec::new());
        for row in &links {
            let (id, target): (Uuid, String) = (row.get(0), row.get(1));
            let known: Option<Uuid> = row.get(2);
            let found = lead(&id, &target);
            if found != known {
                from.push(id);
                targets.push(target);
                to.push(found);
            }
        }
        if from.is_empty() {
            return Ok(());
        }
        self.rows_in(
            MemoryChoice::All,
            "save where links lead",
            "UPDATE knowledge.links l SET to_id = n.to_id \
             FROM unnest($1::uuid[], $2::text[], $3::uuid[]) AS n(from_id, target, to_id) \
             WHERE l.from_id = n.from_id AND l.target = n.target",
            &[&from, &targets, &to],
        )
        .await
        .map(|_| ())
    }

    async fn note_run(&self, run: &Run<'_>) -> Result<(), String> {
        self.rows_in(
            MemoryChoice::Work,
            "note a run",
            "INSERT INTO knowledge.script_runs \
               (source, area, database_name, changed, statements, error) \
             VALUES ($1, 'work', $2, $3, $4, $5)",
            &[
                &run.source,
                &run.database,
                &run.changed,
                &i32::try_from(run.statements).unwrap_or(i32::MAX),
                &run.error,
            ],
        )
        .await
        .map(|_| ())
    }
}

struct Run<'a> {
    source: &'a str,
    database: &'a str,
    changed: bool,
    statements: usize,
    error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct DocumentLine {
    source: String,
    title: String,
    kind: PageKind,
    engine: NoteEngine,
    only_reads: Option<bool>,
    area: MemoryChoice,
}

fn line(
    source: String,
    title: String,
    page: &serde_json::Value,
    area: &str,
) -> Option<DocumentLine> {
    Some(DocumentLine {
        source,
        title,
        kind: serde_json::from_value(page["kind"].clone()).ok()?,
        engine: serde_json::from_value(page["engine"].clone()).ok()?,
        only_reads: page["only_reads"].as_bool(),
        area: MemoryChoice::from_stored(area)?,
    })
}

const LINE_COLUMNS: &str = "substr(d.uri, 9), d.title, d.metadata->'page', d.area";

/// All the documents that the memory in use may show, and the links between them by position.
#[derive(Debug, Serialize)]
pub(crate) struct Overview {
    memory_area: MemoryChoice,
    documents: Vec<DocumentLine>,
    links: Vec<(usize, usize)>,
    /// Names in the texts that lead to no document.
    missing: i64,
}

#[derive(Debug, Serialize)]
struct PastRun {
    database: String,
    changed: bool,
    error: Option<String>,
    ran_at: Timestamp,
}

#[derive(Debug, Serialize)]
pub(crate) struct Document {
    #[serde(flatten)]
    line: DocumentLine,
    licensed: bool,
    text: String,
    /// Documents that this one names, and those that name it.
    links: Vec<DocumentLine>,
    named_by: Vec<DocumentLine>,
    missing: Vec<String>,
    script: Option<Script>,
    /// The library hides a password in it, so it cannot run as it is.
    hides_a_password: bool,
    runs: Vec<PastRun>,
}

pub(crate) async fn overview(
    State(st): State<Arc<NeroControlPlane>>,
    Query(query): Query<crate::memory_choice::AreaQuery>,
) -> Result<Json<Overview>, ApiError> {
    let choice = st.memory_choice_for(query.memory_area, None).await?;
    let mut view = Overview {
        memory_area: choice,
        documents: Vec::new(),
        links: Vec::new(),
        missing: 0,
    };
    if !st.pg.is_configured() {
        return Ok(Json(view));
    }
    let down = |e| (StatusCode::SERVICE_UNAVAILABLE, e);
    let rows = st
        .pg
        .rows_in(
            choice,
            "list the library",
            &format!(
                "SELECT {LINE_COLUMNS}, d.id FROM knowledge.documents d \
                 WHERE d.uri LIKE 'library:%' ORDER BY d.uri"
            ),
            &[],
        )
        .await
        .map_err(down)?;
    let mut places: HashMap<Uuid, usize> = HashMap::new();
    for row in &rows {
        if let Some(line) = line(row.get(0), row.get(1), &row.get(2), row.get(3)) {
            places.insert(row.get(4), view.documents.len());
            view.documents.push(line);
        }
    }
    let links = st
        .pg
        .rows_in(
            choice,
            "list links",
            "SELECT DISTINCT from_id, to_id FROM knowledge.links WHERE to_id IS NOT NULL",
            &[],
        )
        .await
        .map_err(down)?;
    view.links = links
        .iter()
        .filter_map(|row| Some((*places.get(&row.get(0))?, *places.get(&row.get(1))?)))
        .collect();
    let missing = st
        .pg
        .rows_in(
            choice,
            "count missing links",
            "SELECT count(*) FROM knowledge.links WHERE to_id IS NULL",
            &[],
        )
        .await
        .map_err(down)?;
    view.missing = missing.first().map_or(0, |row| row.get(0));
    Ok(Json(view))
}

#[derive(Debug, Deserialize)]
pub(crate) struct DocumentQuery {
    source: String,
    memory_area: Option<MemoryChoice>,
}

pub(crate) async fn document(
    State(st): State<Arc<NeroControlPlane>>,
    Query(query): Query<DocumentQuery>,
) -> Result<Json<Document>, ApiError> {
    let choice = st.memory_choice_for(query.memory_area, None).await?;
    load_document(&st.pg, choice, &query.source, None)
        .await
        .map_err(|e| (StatusCode::SERVICE_UNAVAILABLE, e))?
        .map(Json)
        .ok_or_else(|| {
            (
                StatusCode::NOT_FOUND,
                format!("'{}' is not in the library", query.source),
            )
        })
}

async fn load_document(
    pg: &PgStore,
    choice: MemoryChoice,
    source: &str,
    written_for: Option<Placeholder>,
) -> Result<Option<Document>, String> {
    if !pg.is_configured() {
        return Ok(None);
    }
    let rows = pg
        .rows_in(
            choice,
            "read a document",
            &format!(
                "SELECT {LINE_COLUMNS}, d.id, t.text FROM knowledge.documents d \
                 LEFT JOIN LATERAL ({WHOLE_TEXT}) AS t ON true WHERE d.uri = $1"
            ),
            &[&format!("library:{source}")],
        )
        .await?;
    let Some(row) = rows.first() else {
        return Ok(None);
    };
    let page: serde_json::Value = row.get(2);
    let Some(own) = line(row.get(0), row.get(1), &page, row.get(3)) else {
        return Ok(None);
    };
    let id: Uuid = row.get(4);
    let text: String = row.get::<_, Option<String>>(5).unwrap_or_default();

    let near = async |statement: &str| -> Result<Vec<DocumentLine>, String> {
        Ok(pg
            .rows_in(choice, "read links", statement, &[&id])
            .await?
            .iter()
            .filter_map(|row| line(row.get(0), row.get(1), &row.get(2), row.get(3)))
            .collect())
    };
    let links = near(&format!(
        "SELECT DISTINCT {LINE_COLUMNS} FROM knowledge.links l \
         JOIN knowledge.documents d ON d.id = l.to_id WHERE l.from_id = $1 ORDER BY 1"
    ))
    .await?;
    let named_by = near(&format!(
        "SELECT DISTINCT {LINE_COLUMNS} FROM knowledge.links l \
         JOIN knowledge.documents d ON d.id = l.from_id WHERE l.to_id = $1 ORDER BY 1"
    ))
    .await?;
    let missing = pg
        .rows_in(
            choice,
            "read missing links",
            "SELECT target FROM knowledge.links WHERE from_id = $1 AND to_id IS NULL ORDER BY 1",
            &[&id],
        )
        .await?
        .iter()
        .map(|row| row.get(0))
        .collect();
    let script = match own.kind {
        PageKind::Script => Some(read_script(pg, choice, id, &own, &text, written_for).await?),
        PageKind::Procedure => None,
    };
    let runs = pg
        .rows_in(
            choice,
            "list past runs",
            "SELECT jsonb_build_object('database', database_name, 'changed', changed, \
               'error', error, 'ran_at', ran_at) \
             FROM knowledge.script_runs WHERE source = $1 ORDER BY ran_at DESC LIMIT $2",
            &[&own.source, &RUNS_SHOWN],
        )
        .await?
        .iter()
        .filter_map(|row| {
            let run: serde_json::Value = row.get(0);
            Some(PastRun {
                database: run["database"].as_str()?.to_string(),
                changed: run["changed"].as_bool()?,
                error: run["error"].as_str().map(str::to_string),
                ran_at: serde_json::from_value(run["ran_at"].clone()).ok()?,
            })
        })
        .collect();
    Ok(Some(Document {
        licensed: page["licensed"].as_bool().unwrap_or(false),
        hides_a_password: script
            .as_ref()
            .is_some_and(|s| s.statements.iter().any(|s| s.sql.contains(HIDDEN))),
        line: own,
        text,
        links,
        named_by,
        missing,
        script,
        runs,
    }))
}

/// Reads a script with the texts of those that it calls.
async fn read_script(
    pg: &PgStore,
    choice: MemoryChoice,
    id: Uuid,
    own: &DocumentLine,
    text: &str,
    written_for: Option<Placeholder>,
) -> Result<Script, String> {
    let called: BTreeMap<String, String> = pg
        .rows_in(
            choice,
            "read called scripts",
            &format!(
                "WITH RECURSIVE called(id, depth) AS ( \
                   SELECT $1::uuid, 0 \
                   UNION SELECT l.to_id, c.depth + 1 FROM called c \
                     JOIN knowledge.links l ON l.from_id = c.id \
                     WHERE l.to_id IS NOT NULL AND c.depth < $2) \
                 SELECT substr(d.uri, 9), t.text FROM knowledge.documents d \
                 LEFT JOIN LATERAL ({WHOLE_TEXT}) AS t ON true \
                 WHERE d.id IN (SELECT id FROM called WHERE depth > 0) \
                   AND d.metadata->'page'->>'kind' = 'script' LIMIT 50"
            ),
            &[&id, &CALL_DEPTH],
        )
        .await?
        .iter()
        .map(|row| {
            let text: Option<String> = row.get(1);
            (row.get(0), text.unwrap_or_default())
        })
        .collect();
    let directory = Directory::new(called.keys().map(String::as_str));
    let text_of = |name: &str| {
        directory
            .find(&own.source, name)
            .and_then(|found| called.get(found))
            .cloned()
    };
    // A script that says nothing about its engine is read for the database that it runs on.
    let placeholder = match own.engine {
        NoteEngine::Oracle => Placeholder::Colon,
        NoteEngine::Postgresql => Placeholder::Dollar,
        NoteEngine::Any => written_for.unwrap_or(Placeholder::Colon),
    };
    Ok(script_values::read(text, placeholder, &text_of))
}

#[derive(Debug, Deserialize)]
pub(crate) struct RunRequest {
    pub(crate) source: String,
    pub(crate) database: String,
    #[serde(default)]
    pub(crate) values: BTreeMap<String, String>,
    /// The operator knows that it uses an Oracle option that is paid apart.
    #[serde(default)]
    pub(crate) licensed: bool,
}

/// What came of the wish to run a script.
#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RunAnswer {
    Tables(Vec<Table>),
    /// It changes something, so it waits for the operator's yes.
    Waits(Box<Approval>),
}

/// The parts of the server that a run needs.
pub(crate) struct Runner<'a> {
    pub(crate) pg: &'a PgStore,
    pub(crate) sentinel: &'a NeroSentinelEngine,
    pub(crate) approvals: &'a ApprovalDesk,
}

impl Runner<'_> {
    /// Runs a script that only reads, or files a request for one that changes something.
    pub(crate) async fn run(
        &self,
        choice: MemoryChoice,
        request: &RunRequest,
        asker: &Asker,
    ) -> Result<RunAnswer, String> {
        let target = self
            .sentinel
            .fleet
            .get(&request.database)
            .ok_or_else(|| format!("database '{}' is not registered", request.database))?
            .config;
        let written_for =
            script_run::placeholder(target.engine).ok_or("NERO runs no scripts on this engine")?;
        let document = load_document(self.pg, choice, &request.source, Some(written_for))
            .await?
            .ok_or_else(|| format!("'{}' is not in the library", request.source))?;
        // The databases are work (ADR-0036), and so are the requests about them.
        if document.line.area != MemoryChoice::Work {
            return Err("only scripts of the work memory run on a database".to_string());
        }
        let script = document
            .script
            .ok_or("this is a procedure to read, not a script")?;
        let fits = match document.line.engine {
            NoteEngine::Any => true,
            NoteEngine::Oracle => target.engine == DbEngine::Oracle,
            NoteEngine::Postgresql => target.engine == DbEngine::Postgresql,
        };
        if !fits {
            return Err("the script is not written for the engine of this database".to_string());
        }
        if document.licensed && !request.licensed {
            return Err(
                "it uses the Diagnostics or Tuning Pack, which Oracle sells apart: the operator \
                 must confirm the licence on the Knowledge page"
                    .to_string(),
            );
        }
        if document.hides_a_password {
            return Err(
                "the library hides a password in it, so it cannot run from here".to_string(),
            );
        }
        let changes = match script.not_run_because {
            None => false,
            Some(NotRun::NotOnlyReads) => true,
            Some(NotRun::Empty) => return Err("it has no statement to run".to_string()),
            Some(NotRun::AsksForAName) => {
                return Err(
                    "it asks for the name of an object, which cannot be passed apart from \
                            its text"
                        .to_string(),
                )
            }
            Some(NotRun::CallsOutside) => {
                return Err("it calls other files or programs".to_string())
            }
        };
        let statements = script_run::bind(&script.statements, &request.values)?;
        if changes {
            let change = Change::RunScript {
                source: document.line.source,
                database: request.database.clone(),
                statements,
            };
            return self
                .approvals
                .propose(self.pg, self.sentinel, change, asker)
                .await
                .map(|approval| RunAnswer::Waits(Box::new(approval)));
        }
        let count = statements.len();
        let answer = script_run::run(&target, statements).await;
        let error = match &answer {
            Ok(tables) => tables.iter().find_map(|t| t.error.clone()),
            Err(e) => Some(e.clone()),
        };
        let run = Run {
            source: &document.line.source,
            database: &request.database,
            changed: false,
            statements: count,
            error,
        };
        let _ = self
            .pg
            .record_write("library.run", self.pg.note_run(&run).await);
        answer.map(RunAnswer::Tables)
    }
}

pub(crate) async fn run(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Query(query): Query<crate::memory_choice::AreaQuery>,
    Json(request): Json<RunRequest>,
) -> Result<Json<RunAnswer>, ApiError> {
    require_admin(&st, &headers)?;
    if st.gateway.kill_switch_enabled() {
        return Err((
            StatusCode::CONFLICT,
            "the kill switch is on: no database is contacted".to_string(),
        ));
    }
    let choice = st.memory_choice_for(query.memory_area, None).await?;
    let asker = Asker {
        run_id: "knowledge-page".to_string(),
        agent: "operator".to_string(),
        tainted: false,
    };
    Runner {
        pg: &st.pg,
        sentinel: &st.sentinel,
        approvals: &st.approvals,
    }
    .run(choice, &request, &asker)
    .await
    .map(Json)
    .map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, e))
}

impl NeroControlPlane {
    /// Runs the statements that the operator said yes to. The work goes on if the page is closed.
    pub(crate) async fn run_approved_script(
        &self,
        source: &str,
        database: &str,
        statements: &[BoundStatement],
    ) -> Result<(), ApiError> {
        let config = self
            .sentinel
            .fleet
            .get(database)
            .ok_or_else(|| {
                (
                    StatusCode::NOT_FOUND,
                    format!("database '{database}' is not registered"),
                )
            })?
            .config;
        let count = statements.len();
        let answer = script_run::change(&config, statements.to_vec()).await;
        let error = match answer {
            Ok(tables) => tables.iter().enumerate().find_map(|(i, table)| {
                let error = table.error.as_ref()?;
                Some(format!(
                    "stopped at statement {} of {count}: {error}",
                    i + 1
                ))
            }),
            Err(e) => Some(e),
        };
        let run = Run {
            source,
            database,
            changed: true,
            statements: count,
            error: error.clone(),
        };
        let _ = self
            .pg
            .record_write("library.run", self.pg.note_run(&run).await);
        match error {
            None => Ok(()),
            Some(error) => Err((StatusCode::BAD_GATEWAY, error)),
        }
    }
}

/// Tables as short text for the chat, which does not need every row.
pub(crate) fn tables_as_text(tables: &[Table], rows_each: usize) -> String {
    let mut out = String::new();
    for (i, table) in tables.iter().enumerate() {
        let _ = writeln!(out, "-- statement {}", i + 1);
        if let Some(error) = &table.error {
            let _ = writeln!(out, "failed: {error}");
            continue;
        }
        let _ = writeln!(out, "{}", table.columns.join(" | "));
        for row in table.rows.iter().take(rows_each) {
            let cells: Vec<&str> = row.iter().map(|c| c.as_deref().unwrap_or("NULL")).collect();
            let _ = writeln!(out, "{}", cells.join(" | "));
        }
        if table.more || table.rows.len() > rows_each {
            let _ = writeln!(out, "(more rows are not shown)");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::approvals::{approve, ApprovalStatus};
    use crate::library::Library;
    use crate::{GpuResourceManager, ToolGateway};
    use axum::extract::Path;
    use nero_model_router::ModelRouter;
    use serde_json::json;

    #[test]
    fn the_chat_gets_short_tables() {
        let table = Table {
            columns: vec!["a".into(), "b".into()],
            rows: vec![vec![Some("1".into()), None]; 3],
            ..Table::default()
        };
        let text = tables_as_text(&[table, Table::failed("no table")], 2);
        assert_eq!(text.matches("1 | NULL").count(), 2);
        assert!(text.contains("(more rows are not shown)") && text.contains("failed: no table"));
    }

    /// `NERO_DATABASE_URL=... NERO_TEST_PG_PORT=... NERO_SENTINEL_SECRET_TEST_ADMIN=... \
    ///  cargo test -p nero-control-plane knowledge -- --ignored`
    #[tokio::test]
    #[ignore = "needs PostgreSQL with the migrations applied"]
    async fn documents_are_linked_and_scripts_run_or_wait() {
        let root = std::env::temp_dir().join(format!("nero-knowledge-{}", Uuid::new_v4()));
        let write = |name: &str, text: &str| {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().expect("folder")).expect("folder");
            std::fs::write(path, text).expect("file");
        };
        write(
            "work/guide.md",
            "# Locks\nRun [who waits](sql/waits.sql), then [[missing note]] and [[diary]].\n",
        );
        write(
            "work/sql/waits.sql",
            "-- Who waits\n-- Runbook: guide.md\n\nSELECT pid::text AS waiting, :'who' AS who FROM pg_stat_activity\n\nWHERE pid = pg_backend_pid();\n",
        );
        write(
            "work/sql/grow.sql",
            "CREATE TABLE IF NOT EXISTS nero_grow (a int);\nINSERT INTO nero_grow VALUES (:'n');\nDROP TABLE nero_grow;\n",
        );
        write("home/diary.md", "# Diary\nSee [[guide]] and [[trip]].\n");
        write("home/trip.md", "# Trip\nTo the sea.\n");
        write("home/trip.sql", "SELECT 1 AS days FROM pg_class LIMIT 1;\n");

        let mut st = NeroControlPlane::new(
            Arc::new(ToolGateway::new().with_admin_token("test-token")),
            Arc::new(GpuResourceManager::for_rtx_5070_ti(true)),
            Arc::new(ModelRouter::new(3, std::time::Duration::from_secs(5))),
        );
        assert!(st.pg.is_configured(), "NERO_DATABASE_URL");
        st.library = Library::of(&format!(
            "k-work:work={0}/work,k-home:personal={0}/home",
            root.display()
        ));
        st.refresh_library().await.expect("reading");
        let port: u16 = std::env::var("NERO_TEST_PG_PORT")
            .ok()
            .and_then(|p| p.parse().ok())
            .unwrap_or(5432);
        let mut target = json!({
            "name": "live", "engine": "postgresql", "host": "127.0.0.1", "port": port,
            "environment": "lab", "username": "postgres", "credential_ref": "TEST_ADMIN",
            "tls": "disable"
        });
        let register = |st: &NeroControlPlane, target: &serde_json::Value| {
            let config = serde_json::from_value(target.clone()).expect("target");
            st.sentinel.fleet.register(config).expect("registered");
        };
        register(&st, &target);
        let st = Arc::new(st);
        let see = async |choice: MemoryChoice| {
            let query = crate::memory_choice::AreaQuery {
                memory_area: Some(choice),
            };
            overview(State(Arc::clone(&st)), Query(query))
                .await
                .expect("overview")
                .0
        };

        // Work sees only work, and the name of a personal note leads nowhere.
        let work = see(MemoryChoice::Work).await;
        let sources: Vec<&str> = work.documents.iter().map(|d| d.source.as_str()).collect();
        assert_eq!(
            sources,
            [
                "k-work/guide.md",
                "k-work/sql/grow.sql",
                "k-work/sql/waits.sql"
            ]
        );
        let mut links = work.links.clone();
        links.sort_unstable();
        assert_eq!(links, [(0, 2), (2, 0)]);
        assert_eq!(work.missing, 2);
        let all = see(MemoryChoice::All).await;
        assert_eq!((all.documents.len(), all.links.len()), (6, 3));
        assert_eq!(see(MemoryChoice::Personal).await.links.len(), 1);

        let guide = load_document(&st.pg, MemoryChoice::Work, "k-work/guide.md", None)
            .await
            .expect("read")
            .expect("guide");
        assert_eq!(guide.links[0].source, "k-work/sql/waits.sql");
        assert_eq!(guide.named_by.len(), 1);
        assert_eq!(guide.missing, ["diary", "missing note"]);
        let hidden = load_document(&st.pg, MemoryChoice::Work, "k-home/diary.md", None).await;
        assert!(hidden.expect("read").is_none());

        let mut headers = HeaderMap::new();
        let wish = |source: &str, values: serde_json::Value| RunRequest {
            source: source.to_string(),
            database: "live".to_string(),
            values: serde_json::from_value(values).expect("values"),
            licensed: false,
        };
        let go = async |headers: &HeaderMap, request: RunRequest| {
            let query = crate::memory_choice::AreaQuery {
                memory_area: Some(MemoryChoice::Work),
            };
            run(
                State(Arc::clone(&st)),
                headers.clone(),
                Query(query),
                Json(request),
            )
            .await
            .map(|answer| answer.0)
        };
        let values = json!({ "who": "me" });
        let refused = go(&headers, wish("k-work/sql/waits.sql", values.clone())).await;
        assert_eq!(refused.err().map(|e| e.0), Some(StatusCode::UNAUTHORIZED));
        headers.insert("x-nero-admin-token", "test-token".parse().expect("header"));
        let Ok(RunAnswer::Tables(tables)) =
            go(&headers, wish("k-work/sql/waits.sql", values.clone())).await
        else {
            panic!("a script that only reads runs at once");
        };
        assert_eq!(tables[0].columns, ["waiting", "who"]);
        assert_eq!(tables[0].rows[0][1].as_deref(), Some("me"));
        let request = wish("k-home/trip.sql", json!({}));
        let personal = Runner {
            pg: &st.pg,
            sentinel: &st.sentinel,
            approvals: &st.approvals,
        }
        .run(MemoryChoice::All, &request, &Asker::default())
        .await;
        assert!(personal.is_err_and(|e| e.contains("work memory")));
        let missing = go(&headers, wish("k-work/sql/waits.sql", json!({}))).await;
        assert!(missing.is_err_and(|e| e.1.contains("who")));

        // A change needs an account of its own, then the yes, and runs what was shown.
        let grow = || wish("k-work/sql/grow.sql", json!({ "n": "1" }));
        assert!(go(&headers, grow())
            .await
            .is_err_and(|e| e.1.contains("account for changes")));
        target["change_username"] = json!("postgres");
        target["change_credential_ref"] = json!("TEST_ADMIN");
        register(&st, &target);
        let Ok(RunAnswer::Waits(waiting)) = go(&headers, grow()).await else {
            panic!("a script that changes something waits");
        };
        write("work/sql/grow.sql", "DROP DATABASE nero;\n");
        st.refresh_library().await.expect("second reading");
        let done = approve(
            State(Arc::clone(&st)),
            headers.clone(),
            Path(waiting.id.clone()),
        )
        .await
        .expect("approved");
        assert_eq!(done.status, ApprovalStatus::Approved);
        assert_eq!(done.outcome.as_deref(), Some("done"));
        let grown = load_document(&st.pg, MemoryChoice::Work, "k-work/sql/grow.sql", None)
            .await
            .expect("read")
            .expect("script");
        assert!(grown.runs[0].changed && grown.runs[0].error.is_none());

        // The chat runs the same way, and cannot write a script of its own into a request.
        let asker = Asker {
            tainted: true,
            ..Asker::default()
        };
        let chat = crate::sentinel_chat::SentinelTools {
            sentinel: Arc::clone(&st.sentinel),
            pg: Arc::clone(&st.pg),
            router: Arc::clone(&st.router),
            approvals: Arc::clone(&st.approvals),
        };
        let ask = async |tool: &str, args: serde_json::Value| {
            nero_harness::DatabaseTools::call(&chat, tool, &args, &asker).await
        };
        let read = ask(
            "script_run",
            json!({ "source": "k-work/sql/waits.sql", "database": "live", "values": values }),
        )
        .await;
        assert!(
            read["answer"].as_str().is_some_and(|a| a.contains("| me")),
            "{read}"
        );
        let personal = ask(
            "script_run",
            json!({ "source": "k-home/trip.sql", "database": "live" }),
        )
        .await;
        assert_eq!(personal["ok"], false);
        let forged = ask(
            "change_propose",
            json!({ "action": "run_script", "source": "k-work/sql/waits.sql",
                    "database": "live", "statements": [{ "sql": "DROP TABLE x", "values": [] }] }),
        )
        .await;
        assert_eq!(forged["ok"], false, "{forged}");

        std::fs::remove_dir_all(&root).expect("clean");
        let mut st = Arc::into_inner(st);
        if let Some(st) = st.as_mut() {
            st.library = Library::of("");
            st.refresh_library().await.expect("forgotten");
        }
    }
}
