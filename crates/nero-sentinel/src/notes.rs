//! Repair notes: what a fault means, how to look at it, how to repair it, when to ignore it.
//!
//! The notes in `notes/` come with the program and name their sources. The operator adds their
//! own. Every query in a note only reads.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::RwLock;
use thiserror::Error;

const MAX_BODY_CHARS: usize = 8000;
const MAX_OWN_NOTES: usize = 500;

const BUILTIN: &[(&str, &str)] = &[
    ("connections", include_str!("../notes/connections.md")),
    ("corruption", include_str!("../notes/corruption.md")),
    (
        "idle-in-transaction",
        include_str!("../notes/idle-in-transaction.md"),
    ),
    (
        "locks-and-deadlocks",
        include_str!("../notes/locks-and-deadlocks.md"),
    ),
    (
        "oracle-archiver",
        include_str!("../notes/oracle-archiver.md"),
    ),
    (
        "oracle-corruption",
        include_str!("../notes/oracle-corruption.md"),
    ),
    (
        "oracle-data-guard",
        include_str!("../notes/oracle-data-guard.md"),
    ),
    (
        "oracle-internal-error",
        include_str!("../notes/oracle-internal-error.md"),
    ),
    ("oracle-locks", include_str!("../notes/oracle-locks.md")),
    ("oracle-rman", include_str!("../notes/oracle-rman.md")),
    (
        "oracle-shared-memory",
        include_str!("../notes/oracle-shared-memory.md"),
    ),
    (
        "oracle-snapshot-too-old",
        include_str!("../notes/oracle-snapshot-too-old.md"),
    ),
    ("out-of-memory", include_str!("../notes/out-of-memory.md")),
    (
        "postgresql-archiving",
        include_str!("../notes/postgresql-archiving.md"),
    ),
    (
        "postgresql-replication",
        include_str!("../notes/postgresql-replication.md"),
    ),
    ("storage-full", include_str!("../notes/storage-full.md")),
    (
        "transaction-id-wraparound",
        include_str!("../notes/transaction-id-wraparound.md"),
    ),
    ("unreachable", include_str!("../notes/unreachable.md")),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteEngine {
    Any,
    Postgresql,
    Oracle,
}

impl NoteEngine {
    #[must_use]
    pub fn covers(self, wanted: Option<Self>) -> bool {
        match wanted {
            None | Some(Self::Any) => true,
            Some(engine) => self == Self::Any || self == engine,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    /// 1 to 63 letters, digits, `.`, `_` or `-`.
    pub name: String,
    pub title: String,
    pub engine: NoteEngine,
    /// Finding codes, log signatures and error numbers this note is about.
    #[serde(default)]
    pub codes: Vec<String>,
    #[serde(default)]
    pub sources: Vec<String>,
    pub body: String,
    /// Came with the program, so it cannot be changed or removed.
    #[serde(default)]
    pub builtin: bool,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum NoteError {
    #[error("the name must be 1 to 63 letters, digits, '.', '_' or '-'")]
    Name,
    #[error("the title must be 1 to 200 characters on one line")]
    Title,
    #[error("the text must be 1 to {MAX_BODY_CHARS} characters")]
    Body,
    #[error("at most 50 codes and 10 sources, each at most 300 characters on one line")]
    Lists,
    #[error("sources must be https addresses")]
    Source,
    #[error("'{0}' came with the program and cannot be changed")]
    Builtin(String),
    #[error("at most {MAX_OWN_NOTES} notes of your own")]
    TooMany,
    #[error("there is no note '{0}'")]
    NotFound(String),
}

impl Note {
    /// The statements of the note with the engine each one is for.
    pub fn statements(&self) -> impl Iterator<Item = (NoteEngine, &str)> {
        self.body
            .split("```sql")
            .skip(1)
            .filter_map(|rest| rest.split("```").next())
            .map(|sql| {
                let engine = match self.engine {
                    NoteEngine::Any if sql.contains("v$") || sql.contains("dba_") => {
                        NoteEngine::Oracle
                    }
                    NoteEngine::Any => NoteEngine::Postgresql,
                    engine => engine,
                };
                (engine, sql.trim())
            })
    }

    pub fn validate(&self) -> Result<(), NoteError> {
        let one_line =
            |s: &str, max| !s.trim().is_empty() && s.len() <= max && !s.contains(char::is_control);
        if !crate::fleet::is_valid_target_name(&self.name) {
            return Err(NoteError::Name);
        }
        if !one_line(&self.title, 200) {
            return Err(NoteError::Title);
        }
        if self.body.trim().is_empty() || self.body.chars().count() > MAX_BODY_CHARS {
            return Err(NoteError::Body);
        }
        if self.codes.len() > 50
            || self.sources.len() > 10
            || !self
                .codes
                .iter()
                .chain(&self.sources)
                .all(|s| one_line(s, 300))
        {
            return Err(NoteError::Lists);
        }
        if !self.sources.iter().all(|s| s.starts_with("https://")) {
            return Err(NoteError::Source);
        }
        Ok(())
    }

    /// What is searched by meaning.
    #[must_use]
    pub fn search_text(&self) -> String {
        format!("{}\n{}\n{}", self.title, self.codes.join(", "), self.body)
    }

    fn parse(name: &str, text: &str) -> Option<Self> {
        let normalized = text.replace("\r\n", "\n");
        let (head, body) = normalized.split_once("\n---\n")?;
        let mut lines = head.lines();
        let mut note = Self {
            name: name.to_string(),
            title: lines.next()?.strip_prefix("# ")?.to_string(),
            engine: NoteEngine::Any,
            codes: Vec::new(),
            sources: Vec::new(),
            body: body.trim().to_string(),
            builtin: true,
        };
        for line in lines {
            match line.split_once(": ")? {
                ("engine", "any") => note.engine = NoteEngine::Any,
                ("engine", "postgresql") => note.engine = NoteEngine::Postgresql,
                ("engine", "oracle") => note.engine = NoteEngine::Oracle,
                ("codes", codes) => note.codes = codes.split(", ").map(str::to_string).collect(),
                ("source", source) => note.sources.push(source.to_string()),
                _ => return None,
            }
        }
        Some(note)
    }
}

/// The notes in memory, searchable by code and by word.
pub struct NoteBook {
    notes: RwLock<Vec<Note>>,
}

impl Default for NoteBook {
    fn default() -> Self {
        Self {
            notes: RwLock::new(
                BUILTIN
                    .iter()
                    .filter_map(|(name, text)| Note::parse(name, text))
                    .collect(),
            ),
        }
    }
}

impl NoteBook {
    #[must_use]
    pub fn list(&self) -> Vec<Note> {
        self.notes.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    #[must_use]
    pub fn get(&self, name: &str) -> Option<Note> {
        self.list().into_iter().find(|n| n.name == name)
    }

    /// Checks a note of the operator without storing it.
    pub fn accepts(&self, note: &Note) -> Result<(), NoteError> {
        note.validate()?;
        let notes = self.notes.read().unwrap_or_else(|e| e.into_inner());
        match notes.iter().find(|n| n.name == note.name) {
            Some(old) if old.builtin => Err(NoteError::Builtin(note.name.clone())),
            Some(_) => Ok(()),
            None if notes.iter().filter(|n| !n.builtin).count() >= MAX_OWN_NOTES => {
                Err(NoteError::TooMany)
            }
            None => Ok(()),
        }
    }

    /// Adds or replaces a note of the operator.
    pub fn put(&self, mut note: Note) -> Result<(), NoteError> {
        self.accepts(&note)?;
        note.builtin = false;
        let mut notes = self.notes.write().unwrap_or_else(|e| e.into_inner());
        notes.retain(|n| n.name != note.name);
        notes.push(note);
        Ok(())
    }

    /// The note can be removed: it exists and belongs to the operator.
    pub fn removable(&self, name: &str) -> Result<(), NoteError> {
        match self.get(name) {
            None => Err(NoteError::NotFound(name.to_string())),
            Some(note) if note.builtin => Err(NoteError::Builtin(name.to_string())),
            Some(_) => Ok(()),
        }
    }

    pub fn remove(&self, name: &str) -> Result<(), NoteError> {
        self.removable(name)?;
        let mut notes = self.notes.write().unwrap_or_else(|e| e.into_inner());
        notes.retain(|n| n.name != name);
        Ok(())
    }

    /// Notes that name one of the codes in `query`, the operator's own first.
    #[must_use]
    pub fn by_code(&self, query: &str, engine: Option<NoteEngine>) -> Vec<Note> {
        let wanted: HashSet<String> = query
            .split(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '_')))
            .filter(|w| !w.is_empty())
            .map(normal_code)
            .collect();
        let mut found: Vec<Note> = self
            .list()
            .into_iter()
            .filter(|n| n.engine.covers(engine))
            .filter(|n| n.codes.iter().any(|c| wanted.contains(&normal_code(c))))
            .collect();
        found.sort_by_key(|n| n.builtin);
        found
    }

    /// Notes that share words with `query`, the best first. A word found in few notes counts
    /// more than one found in many.
    #[must_use]
    pub fn by_words(&self, query: &str, engine: Option<NoteEngine>) -> Vec<Note> {
        let wanted = words(query);
        let notes: Vec<(Note, HashSet<String>, HashSet<String>)> = self
            .list()
            .into_iter()
            .filter(|n| n.engine.covers(engine))
            .map(|n| {
                let (title, all) = (words(&n.title), words(&n.search_text()));
                (n, title, all)
            })
            .collect();
        let mut seen_in: HashMap<&String, usize> = HashMap::new();
        for word in &wanted {
            seen_in.insert(
                word,
                notes.iter().filter(|(.., all)| all.contains(word)).count(),
            );
        }
        let total = notes.len() as f64;
        let mut scored: Vec<(f64, Note)> = notes
            .into_iter()
            .filter_map(|(note, title, all)| {
                let score: f64 = wanted
                    .iter()
                    .filter(|w| all.contains(*w))
                    .map(|w| {
                        let rarity = (total / seen_in[w] as f64).ln();
                        rarity * if title.contains(w) { 3.0 } else { 1.0 }
                    })
                    .sum();
                (score > 0.0).then_some((score, note))
            })
            .collect();
        scored.sort_by(|a, b| b.0.total_cmp(&a.0));
        scored.into_iter().map(|(_, note)| note).collect()
    }
}

/// `ora-1555` and `ORA-01555` are the same error.
fn normal_code(code: &str) -> String {
    let upper = code.to_uppercase();
    match upper.split_once('-') {
        Some((prefix, digits))
            if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) =>
        {
            format!("{prefix}-{}", digits.trim_start_matches('0'))
        }
        _ => upper,
    }
}

fn words(text: &str) -> HashSet<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() > 2)
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sql_guard::{inspect_sql, SqlGuardMode};

    fn own(name: &str, codes: &[&str]) -> Note {
        Note {
            name: name.into(),
            title: "Our nightly import".into(),
            engine: NoteEngine::Oracle,
            codes: codes.iter().map(|c| (*c).to_string()).collect(),
            sources: Vec::new(),
            body: "The warehouse import runs at night.".into(),
            builtin: false,
        }
    }

    #[test]
    fn every_builtin_note_is_complete_and_its_queries_only_read() {
        let notes = NoteBook::default().list();
        assert_eq!(notes.len(), BUILTIN.len());
        for note in notes {
            assert_eq!(note.validate(), Ok(()), "{}", note.name);
            assert!(!note.sources.is_empty(), "{}", note.name);
            for part in ["## Meaning", "## Check", "## Fix", "## False alarm"] {
                assert!(note.body.contains(part), "{}: {part}", note.name);
            }
            for block in note.body.split("```sql\n").skip(1) {
                let sql = block.split("```").next().unwrap_or_default();
                let verdict = inspect_sql(sql, SqlGuardMode::StrictReadOnly);
                assert!(verdict.allowed, "{}: {} {sql}", note.name, verdict.reason);
            }
        }
    }

    #[test]
    fn a_code_finds_its_note_however_it_is_written() {
        let book = NoteBook::default();
        for query in ["ORA-01555", "why do I get ora-1555?", "(ORA-01555)"] {
            assert_eq!(book.by_code(query, None)[0].name, "oracle-snapshot-too-old");
        }
        let replica = |engine| {
            book.by_code("replication_lag", Some(engine))[0]
                .name
                .clone()
        };
        assert_eq!(replica(NoteEngine::Oracle), "oracle-data-guard");
        assert_eq!(replica(NoteEngine::Postgresql), "postgresql-replication");
        assert!(book.by_code("ORA-99999", None).is_empty());
    }

    #[test]
    fn words_find_notes_and_unknown_words_find_none() {
        let book = NoteBook::default();
        let first = |q: &str| book.by_words(q, None).first().map(|n| n.name.clone());
        assert_eq!(
            first("transaction counter wraparound").as_deref(),
            Some("transaction-id-wraparound")
        );
        assert_eq!(
            first("shared pool memory").as_deref(),
            Some("oracle-shared-memory")
        );
        assert_eq!(first("zzz qqq"), None);
    }

    #[test]
    fn own_notes_come_first_and_builtin_ones_stay() {
        let book = NoteBook::default();
        assert_eq!(book.put(own("import", &["ORA-01555"])), Ok(()));
        assert_eq!(book.by_code("ORA-01555", None)[0].name, "import");
        assert!(matches!(
            book.put(own("unreachable", &[])),
            Err(NoteError::Builtin(_))
        ));
        assert!(matches!(
            book.remove("unreachable"),
            Err(NoteError::Builtin(_))
        ));
        assert_eq!(book.remove("import"), Ok(()));
        assert!(matches!(book.remove("import"), Err(NoteError::NotFound(_))));

        let mut bad = own("x", &[]);
        bad.sources = vec!["javascript:alert(1)".into()];
        assert_eq!(book.put(bad), Err(NoteError::Source));
    }

    #[test]
    fn parses_crlf_notes_identically_to_lf() {
        let raw = "# CRLF check\r\nengine: postgresql\r\ncodes: 53300\r\nsource: https://www.postgresql.org/docs/current/\r\n---\r\n## Meaning\r\nBody.\r\n\r\n```sql\r\nSELECT 1;\r\n```\r\n";
        let note = Note::parse("crlf-check", raw).expect("CRLF note parses cleanly");
        assert_eq!(note.title, "CRLF check");
        assert_eq!(note.engine, NoteEngine::Postgresql);
        assert_eq!(note.codes, vec!["53300"]);
        assert!(!note.body.contains('\r'));
        let stmts: Vec<_> = note.statements().collect();
        assert_eq!(stmts, vec![(NoteEngine::Postgresql, "SELECT 1;")]);
    }
}
