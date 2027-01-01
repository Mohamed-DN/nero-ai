//! Values that a script asks for, passed apart from its text (ADR-0037).
//!
//! `&owner` of SQL*Plus and `:owner` of psql and of Oracle become bound values. A value is never
//! pasted into a statement, so it cannot change what the statement does.

use crate::sql_guard::{inspect_sql, SqlGuardMode};
use serde::Serialize;
use std::collections::btree_map::{BTreeMap, Entry};

/// One value to fill in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Asked {
    pub name: String,
    /// The question that the script itself asks, from `ACCEPT ... PROMPT`.
    pub about: Option<String>,
    pub default: Option<String>,
    /// It stands for the name of a table or a column, which cannot be a bound value.
    pub is_name: bool,
}

/// A statement whose placeholders are numbered, with the names of its values in order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Statement {
    pub sql: String,
    pub values: Vec<String>,
}

/// How a database writes the first placeholder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placeholder {
    /// `$1`
    Dollar,
    /// `:1`
    Colon,
}

/// What a script needs and what it does.
#[derive(Debug, Clone, Serialize)]
pub struct Script {
    pub asks: Vec<Asked>,
    pub statements: Vec<Statement>,
    /// Why NERO does not run it. `None` when it only reads and every value can be bound.
    pub not_run_because: Option<NotRun>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NotRun {
    Empty,
    /// It changes something, or the guard cannot tell. It runs only after the operator's yes.
    NotOnlyReads,
    /// A value stands for the name of an object.
    AsksForAName,
    /// It calls other files or the system.
    CallsOutside,
}

/// Commands for the client program. They shape the output and are not for the database.
const CLIENT_ONLY: &[&str] = &[
    "SET",
    "SHOW",
    "COL",
    "COLUMN",
    "PROMPT",
    "PRO",
    "TTITLE",
    "TTI",
    "BTITLE",
    "BREAK",
    "BRE",
    "COMPUTE",
    "COMP",
    "CLEAR",
    "CL",
    "UNDEFINE",
    "UNDEF",
    "REM",
    "REMARK",
    "PAUSE",
    "WHENEVER",
    "CLEARS",
    "TIMING",
    "REPFOOTER",
    "REPHEADER",
    "VARIABLE",
    "VAR",
];
/// Files that the script writes its output to are left out as well: the output goes to the page.
const TO_A_FILE: &[&str] = &["SPOOL", "SPO"];
const OUTSIDE: &[&str] = &["HOST", "START", "CONNECT", "CONN", "GET", "SAVE", "EDIT"];

/// Deepest chain of scripts that call each other.
const MAX_CALLS: usize = 3;
/// psql commands that only shape the output.
const PSQL_OUTPUT: &[&str] = &[
    "\\echo",
    "\\qecho",
    "\\pset",
    "\\timing",
    "\\x",
    "\\t",
    "\\a",
    "\\f",
    "\\encoding",
    "\\unset",
    "\\q",
    "\\o",
];

/// Reads a script. `called` gives the text of a script that it calls. One that only shapes the
/// output is left out; any other makes the script one that NERO does not run.
#[must_use]
pub fn read(
    text: &str,
    placeholder: Placeholder,
    called: &dyn Fn(&str) -> Option<String>,
) -> Script {
    read_at(text, placeholder, called, 0)
}

fn read_at(
    text: &str,
    placeholder: Placeholder,
    called: &dyn Fn(&str) -> Option<String>,
    depth: usize,
) -> Script {
    let only_output = |name: &str| {
        depth < MAX_CALLS
            && called(name).is_some_and(|text| {
                let inner = read_at(&text, placeholder, called, depth + 1);
                inner.not_run_because == Some(NotRun::Empty) && inner.asks.is_empty()
            })
    };
    let mut asked: BTreeMap<String, Asked> = BTreeMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut outside = false;
    let mut sql = String::new();
    let mut inside = false;
    let mut after_blank = false;
    let mut in_comment = false;
    let mut in_block = false;
    for line in text.lines() {
        let start = line.trim();
        if in_comment || (start.starts_with("/*") && !start.starts_with("/*+")) {
            in_comment = !start.contains("*/");
            sql.push_str(line);
            sql.push('\n');
            continue;
        }
        let sqlplus = placeholder == Placeholder::Colon;
        if in_block {
            if start == "/" {
                sql.push(BLOCK_ENDS);
                in_block = false;
                inside = false;
            } else {
                sql.push_str(line);
                sql.push('\n');
            }
            continue;
        }
        let word = start.split([' ', '\t', ';']).next().unwrap_or_default();
        let word = word.to_ascii_uppercase();
        let for_client = sqlplus
            && (CLIENT_ONLY.contains(&word.as_str())
                || TO_A_FILE.contains(&word.as_str())
                || matches!(
                    word.as_str(),
                    "ACCEPT" | "ACC" | "DEFINE" | "DEF" | "EXIT" | "QUIT"
                ));
        // In SQL*Plus an empty line leaves the statement, so a command for the client may follow.
        let plain_words = matches!(word.as_str(), "REM" | "PROMPT" | "PRO");
        if inside && (after_blank || plain_words) && for_client {
            sql.push_str(";\n");
            inside = false;
        }
        after_blank = start.is_empty();
        // SQL*Plus also puts a file in the middle of a statement.
        outside |= sqlplus && inside && start.starts_with('@');
        if !inside {
            if let Some(name) = start.strip_prefix('@').filter(|_| sqlplus) {
                let name = name.trim_start_matches('@').split_whitespace().next();
                outside |= !name.is_some_and(|n| only_output(n.trim_end_matches(';')));
                continue;
            }
            if !sqlplus && start.starts_with('\\') {
                match psql_value(start) {
                    Some(ask) => {
                        announce(&mut asked, ask);
                    }
                    None => {
                        let command = start.split_whitespace().next().unwrap_or_default();
                        outside |= !PSQL_OUTPUT.contains(&command);
                    }
                }
                continue;
            }
            if sqlplus && (start.starts_with('!') || OUTSIDE.contains(&word.as_str())) {
                outside = true;
                continue;
            }
            if sqlplus && matches!(word.as_str(), "ACCEPT" | "ACC" | "DEFINE" | "DEF") {
                if let Some(ask) = announced(start) {
                    announce(&mut asked, ask);
                }
                continue;
            }
            if for_client {
                continue;
            }
        }
        if sqlplus && !inside && matches!(word.as_str(), "EXEC" | "EXECUTE") {
            let call = start[word.len()..].trim().trim_end_matches(';');
            sql.push_str(&format!("{BLOCK_STARTS}BEGIN {call}; END;{BLOCK_ENDS}"));
            continue;
        }
        if sqlplus && !inside && opens_block(start) {
            sql.push(BLOCK_STARTS);
            sql.push_str(line);
            sql.push('\n');
            in_block = true;
            continue;
        }
        if sqlplus && start == "/" {
            sql.push_str(";\n");
            inside = false;
            continue;
        }
        sql.push_str(line);
        sql.push('\n');
        let code = start.split("--").next().unwrap_or_default().trim_end();
        if code.ends_with(';') {
            inside = false;
        } else if !code.is_empty() {
            inside = true;
        }
    }

    let mut names = false;
    let mut statements = Vec::new();
    for statement in number_values(&sql, placeholder) {
        // A statement that defines something takes no bound values at all.
        let defines = defines(&statement.sql);
        for (name, is_name) in statement.values.iter().zip(&statement.as_name) {
            let is_name = defines || *is_name;
            names |= is_name;
            if !order.contains(name) {
                order.push(name.clone());
            }
            let ask = asked.entry(name.clone()).or_insert_with(|| Asked {
                name: name.clone(),
                about: None,
                default: None,
                is_name: false,
            });
            ask.is_name |= is_name;
        }
        statements.push(Statement {
            sql: statement.sql,
            values: statement.values,
        });
    }
    let frames = |s: &Statement| placeholder == Placeholder::Dollar && frames_a_read(&s.sql);
    let only_reads = statements
        .iter()
        .all(|s| frames(s) || inspect_sql(&s.sql, SqlGuardMode::StrictReadOnly).allowed);
    // A script that changes something keeps its own transactions and limits.
    if only_reads {
        statements.retain(|s| !frames(s));
    }
    let not_run_because = if outside {
        Some(NotRun::CallsOutside)
    } else if statements.is_empty() {
        Some(NotRun::Empty)
    } else if names {
        Some(NotRun::AsksForAName)
    } else if !only_reads {
        Some(NotRun::NotOnlyReads)
    } else {
        None
    };
    Script {
        asks: order.iter().filter_map(|n| asked.remove(n)).collect(),
        statements,
        not_run_because,
    }
}

/// A name can be announced twice: once with its question, once with its first value.
fn announce(asked: &mut BTreeMap<String, Asked>, ask: Asked) {
    match asked.entry(ask.name.clone()) {
        Entry::Vacant(free) => {
            free.insert(ask);
        }
        Entry::Occupied(mut known) => {
            let known = known.get_mut();
            known.about = ask.about.or(known.about.take());
            known.default = ask.default.or(known.default.take());
        }
    }
}

/// Marks around a block of PL/SQL, whose semicolons belong to it. No script holds them as text.
const BLOCK_STARTS: char = '\u{1}';
const BLOCK_ENDS: char = '\u{2}';

fn defines(sql: &str) -> bool {
    let first = sql.split_whitespace().next().unwrap_or_default();
    ["CREATE", "ALTER", "DROP", "GRANT", "REVOKE", "TRUNCATE"]
        .iter()
        .any(|w| first.eq_ignore_ascii_case(w))
}

/// In SQL*Plus these run only at the line with a single slash.
fn opens_block(line: &str) -> bool {
    let words: Vec<String> = line
        .split(|c: char| c.is_whitespace() || c == '(')
        .filter(|w| !w.is_empty())
        .take(5)
        .map(str::to_ascii_uppercase)
        .collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let created = match words.as_slice() {
        ["BEGIN" | "DECLARE", ..] => return true,
        ["CREATE", "OR", "REPLACE", "EDITIONABLE" | "NONEDITIONABLE", what]
        | ["CREATE", "OR", "REPLACE", what, ..]
        | ["CREATE", what, ..] => *what,
        _ => return false,
    };
    matches!(
        created,
        "PROCEDURE" | "FUNCTION" | "PACKAGE" | "TRIGGER" | "TYPE"
    )
}

/// The start and end of a transaction, and its time limits: NERO runs every script in a read-only
/// transaction of its own, with its own limits.
fn frames_a_read(sql: &str) -> bool {
    let upper = sql.to_ascii_uppercase();
    let words: Vec<&str> = upper
        .split([' ', '\t', '\n', '='])
        .filter(|w| !w.is_empty())
        .collect();
    match words.as_slice() {
        ["BEGIN" | "COMMIT" | "ROLLBACK" | "END"] => true,
        ["BEGIN" | "COMMIT" | "ROLLBACK" | "END" | "START", "TRANSACTION" | "WORK" | "READ" | "ISOLATION", rest @ ..] => {
            !rest.contains(&"WRITE") && !rest.contains(&"PREPARED")
        }
        ["SET", "LOCAL" | "SESSION", name, ..] | ["SET", name, ..] => {
            name.ends_with("_TIMEOUT") || *name == "APPLICATION_NAME"
        }
        _ => false,
    }
}

/// `ACCEPT owner CHAR DEFAULT 'APP' PROMPT 'Owner: '` and `DEFINE owner = APP`.
fn announced(line: &str) -> Option<Asked> {
    let line = line.trim_end_matches(';');
    let mut words = line.split_whitespace().skip(1);
    let first = words.next()?;
    let (name, after_equals) = match line.split_once('=') {
        Some((left, right)) => (left.split_whitespace().nth(1)?, Some(right)),
        None => (first, None),
    };
    let upper = line.to_ascii_uppercase();
    let after = |key: &str| {
        // The letters of both forms match one to one: only ASCII changes its case.
        upper
            .find(key)
            .map(|at| line[at + key.len()..].trim_start())
    };
    Some(Asked {
        name: name.to_ascii_lowercase(),
        about: after(" PROMPT ").and_then(first_value),
        default: after_equals
            .map(str::trim)
            .or_else(|| after(" DEFAULT "))
            .and_then(first_value),
        is_name: false,
    })
}

/// `\set owner app` and `\prompt 'Owner: ' owner`.
fn psql_value(line: &str) -> Option<Asked> {
    let (command, rest) = line.split_once(char::is_whitespace)?;
    let rest = rest.trim();
    let (name, about, default) = match command {
        "\\set" => {
            let (name, value) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            (name, None, first_value(value.trim()))
        }
        "\\prompt" => (
            rest.split_whitespace().next_back()?,
            first_value(rest),
            None,
        ),
        _ => return None,
    };
    Some(Asked {
        name: name.to_ascii_lowercase(),
        about,
        default,
        is_name: false,
    })
}

/// The quoted text, or the first word.
fn first_value(text: &str) -> Option<String> {
    let value = match text.chars().next()? {
        quote @ ('\'' | '"') => text[1..].split(quote).next()?,
        _ => text.split_whitespace().next()?,
    };
    let value = value.trim().trim_end_matches(':').trim_end();
    (!value.is_empty()).then(|| value.to_string())
}

#[derive(Default)]
struct Numbered {
    sql: String,
    values: Vec<String>,
    as_name: Vec<bool>,
    has_code: bool,
}

impl Numbered {
    fn add(&mut self, name: &str, as_name: bool, placeholder: Placeholder) {
        let name = name.to_ascii_lowercase();
        let at = match self.values.iter().position(|v| *v == name) {
            Some(at) => {
                self.as_name[at] |= as_name;
                at
            }
            None => {
                self.values.push(name);
                self.as_name.push(as_name);
                self.values.len() - 1
            }
        };
        let mark = match placeholder {
            Placeholder::Dollar => '$',
            Placeholder::Colon => ':',
        };
        self.sql.push_str(&format!("{mark}{}", at + 1));
        self.has_code = true;
    }
}

/// Splits at the semicolons and numbers the values. A value inside quotes is joined with `||`.
fn number_values(text: &str, placeholder: Placeholder) -> Vec<Numbered> {
    let chars: Vec<char> = text.chars().collect();
    let mut all = Vec::new();
    let mut now = Numbered::default();
    let mut in_block = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        match c {
            '-' if next == Some('-') => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
                continue;
            }
            '/' if next == Some('*') => {
                // Hints stay: they are part of what the author measured.
                let end = (i + 2..chars.len())
                    .find(|e| chars[*e] == '*' && chars.get(e + 1) == Some(&'/'))
                    .map_or(chars.len(), |e| e + 2);
                if chars.get(i + 2) == Some(&'+') {
                    now.sql.extend(&chars[i..end]);
                }
                i = end;
                continue;
            }
            '\'' => {
                i = quoted(&chars, i, &mut now, placeholder);
                continue;
            }
            '"' => {
                let end = (i + 1..chars.len())
                    .find(|e| chars[*e] == '"')
                    .map_or(chars.len(), |e| e + 1);
                let inside: String = chars[i..end].iter().collect();
                match variable(&chars, i + 1, '&') {
                    Some((name, _)) => now.add(&name, true, placeholder),
                    None => now.sql.push_str(&inside),
                }
                now.has_code = true;
                i = end;
                continue;
            }
            BLOCK_STARTS => in_block = true,
            '$' if placeholder == Placeholder::Dollar => {
                // The body of a function or of DO: what looks like a value there is its own text.
                let end = dollar_quoted(&chars, i).unwrap_or(i + 1);
                now.sql.extend(&chars[i..end]);
                now.has_code = true;
                i = end;
                continue;
            }
            ';' if in_block => now.sql.push(c),
            ';' | BLOCK_ENDS => {
                in_block = false;
                let done = std::mem::take(&mut now);
                if done.has_code {
                    all.push(done);
                }
            }
            ':' if next == Some(':') => {
                now.sql.push_str("::");
                i += 2;
                continue;
            }
            // `:new` and `:old` in a trigger
            ':' if in_block && defines(&now.sql) => now.sql.push(c),
            '&' | ':' => {
                let quote = next.filter(|q| c == ':' && matches!(q, '\'' | '"'));
                let from = if quote.is_some() { i + 1 } else { i };
                // `:'name'` and `:"name"` of psql
                let found = match quote {
                    Some(_) => word(&chars, from + 1).map(|(name, end)| (name, end + 1)),
                    None => variable(&chars, i, c),
                };
                if let Some((name, end)) = found {
                    let glued = part_of_a_name(&chars, i, end);
                    let as_name = quote == Some('"')
                        || (quote.is_none() && (glued || after_table_word(&now.sql)));
                    now.add(&name, as_name, placeholder);
                    i = end;
                    continue;
                }
                now.sql.push(c);
            }
            _ => {
                now.has_code |= !c.is_whitespace();
                now.sql.push(c);
            }
        }
        i += 1;
    }
    if now.has_code {
        all.push(now);
    }
    for statement in &mut all {
        statement.sql = statement.sql.trim().to_string();
    }
    all
}

/// Where a text such as `$$...$$` or `$body$...$body$` ends.
fn dollar_quoted(chars: &[char], start: usize) -> Option<usize> {
    let tag_end = (start + 1..chars.len())
        .find(|i| !(chars[*i].is_ascii_alphanumeric() || chars[*i] == '_'))
        .filter(|i| chars[*i] == '$')?;
    let tag = &chars[start..=tag_end];
    chars[tag_end + 1..]
        .windows(tag.len())
        .position(|w| w == tag)
        .map(|at| tag_end + 1 + at + tag.len())
}

/// Copies a text in quotes from `start`, and returns where it ends. `'%&x%'` becomes
/// `('%' || :1 || '%')`.
fn quoted(chars: &[char], start: usize, now: &mut Numbered, placeholder: Placeholder) -> usize {
    now.has_code = true;
    let mut i = start + 1;
    let mut parts: Vec<Result<String, String>> = vec![Ok(String::new())];
    while i < chars.len() {
        match chars[i] {
            '\'' if chars.get(i + 1) == Some(&'\'') => {
                if let Some(Ok(text)) = parts.last_mut() {
                    text.push_str("''");
                }
                i += 2;
            }
            '\'' => {
                i += 1;
                break;
            }
            '&' => match variable(chars, i, '&') {
                Some((name, end)) => {
                    parts.push(Err(name));
                    parts.push(Ok(String::new()));
                    i = end;
                }
                None => {
                    if let Some(Ok(text)) = parts.last_mut() {
                        text.push('&');
                    }
                    i += 1;
                }
            },
            c => {
                if let Some(Ok(text)) = parts.last_mut() {
                    text.push(c);
                }
                i += 1;
            }
        }
    }
    if parts.len() == 1 {
        now.sql.extend(&chars[start..i]);
        return i;
    }
    parts.retain(|p| !matches!(p, Ok(text) if text.is_empty()));
    let joined = parts.len() > 1;
    if joined {
        now.sql.push('(');
    }
    for (n, part) in parts.into_iter().enumerate() {
        if n > 0 {
            now.sql.push_str(" || ");
        }
        match part {
            Ok(text) => now.sql.push_str(&format!("'{text}'")),
            Err(name) => now.add(&name, false, placeholder),
        }
    }
    if joined {
        now.sql.push(')');
    }
    i
}

/// `&name`, `&&name` or `:name` at `at`, and where it ends. The dot after `&name.` belongs to it.
fn variable(chars: &[char], at: usize, mark: char) -> Option<(String, usize)> {
    if chars.get(at) != Some(&mark) {
        return None;
    }
    let double = mark == '&' && chars.get(at + 1) == Some(&'&');
    let (name, end) = word(chars, at + 1 + usize::from(double))?;
    let dot = mark == '&' && chars.get(end) == Some(&'.');
    Some((name, end + usize::from(dot)))
}

fn word(chars: &[char], from: usize) -> Option<(String, usize)> {
    let end = (from..chars.len())
        .find(|i| !(chars[*i].is_ascii_alphanumeric() || chars[*i] == '_'))
        .unwrap_or(chars.len());
    (end > from).then(|| (chars[from..end].iter().collect(), end))
}

/// `&owner..tab`, `dba_&kind` or `tab&n`: the value would become part of an object's name.
fn part_of_a_name(chars: &[char], start: usize, end: usize) -> bool {
    let joins = |c: &char| c.is_ascii_alphanumeric() || matches!(c, '_' | '$' | '#' | '.' | '"');
    let before = start.checked_sub(1).and_then(|i| chars.get(i));
    before.is_some_and(joins) || chars.get(end).is_some_and(joins)
}

fn after_table_word(sql: &str) -> bool {
    let last = sql.split_whitespace().next_back().unwrap_or_default();
    sql.ends_with(char::is_whitespace)
        && ["FROM", "JOIN", "TABLE", "INTO", "UPDATE", "INDEX"]
            .iter()
            .any(|w| last.eq_ignore_ascii_case(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(text: &str, placeholder: Placeholder) -> Statement {
        let script = read(text, placeholder, &|_| None);
        assert_eq!(script.not_run_because, None, "{script:?}");
        assert_eq!(script.statements.len(), 1, "{script:?}");
        script.statements[0].clone()
    }

    #[test]
    fn a_file_in_the_middle_of_a_statement_is_seen() {
        let script = read(
            "WITH\n@names\nSELECT 1 FROM dual\n/\n",
            Placeholder::Colon,
            &|_| None,
        );
        assert_eq!(script.not_run_because, Some(NotRun::CallsOutside));
    }

    #[test]
    fn a_question_and_a_first_value_add_up() {
        let script = read(
            "\\prompt 'How many? ' n\n\\set n 5\nSELECT :n;",
            Placeholder::Dollar,
            &|_| None,
        );
        assert_eq!(script.asks[0].about.as_deref(), Some("How many?"));
        assert_eq!(script.asks[0].default.as_deref(), Some("5"));
    }

    #[test]
    fn a_block_of_code_stays_whole() {
        let oracle = read(
            "SET SERVEROUTPUT ON\nBEGIN\n  dbms_stats.gather_table_stats('&owner', :1);\n  NULL;\nEND;\n/\n\
             CREATE TABLE t (a NUMBER);\nEXEC p(1)\nCREATE OR REPLACE PROCEDURE p IS\nBEGIN NULL; END;\n/\nCOMMIT;\n",
            Placeholder::Colon,
            &|_| None,
        );
        assert_eq!(oracle.not_run_because, Some(NotRun::NotOnlyReads));
        let starts: Vec<&str> = oracle
            .statements
            .iter()
            .map(|s| s.sql.split_whitespace().next().unwrap_or_default())
            .collect();
        assert_eq!(starts, ["BEGIN", "CREATE", "BEGIN", "CREATE", "COMMIT"]);
        assert!(oracle.statements[0].sql.ends_with("END;"));
        assert_eq!(oracle.statements[0].values[0], "owner");
        assert_eq!(oracle.statements[1].sql, "CREATE TABLE t (a NUMBER)");

        let postgres = read(
            "DO $body$ BEGIN PERFORM 1; x := ':no'; END $body$;\nSELECT $$a;b$$, :'v';",
            Placeholder::Dollar,
            &|_| None,
        );
        assert_eq!(postgres.statements.len(), 2, "{postgres:?}");
        assert_eq!(postgres.statements[1].sql, "SELECT $$a;b$$, $1");
        assert!(postgres.statements[0].values.is_empty());
    }

    #[test]
    fn a_sqlplus_script_asks_for_bound_values() {
        let text = "-- Title: big segments\nSET LINESIZE 200\nCOL owner FOR a20\n\
            ACCEPT owner CHAR DEFAULT 'APP' PROMPT 'Owner: '\nDEFINE top = 20\n\
            SELECT /*+ first_rows */ owner, segment_name -- &not_this\nFROM dba_segments\n\
            WHERE owner = UPPER('&owner') AND segment_name LIKE '%&&part%' AND rownum <= &top\n/\n";
        let script = read(text, Placeholder::Colon, &|_| None);
        let statement = one(text, Placeholder::Colon);
        assert_eq!(statement.values, ["owner", "part", "top"]);
        assert!(statement.sql.contains("/*+ first_rows */"));
        assert!(statement.sql.contains("UPPER(:1)"));
        assert!(statement.sql.contains("LIKE ('%' || :2 || '%')"));
        assert!(statement.sql.ends_with("rownum <= :3"));
        assert_eq!(script.asks[0].about.as_deref(), Some("Owner"));
        assert_eq!(script.asks[0].default.as_deref(), Some("APP"));
        assert_eq!(script.asks[2].default.as_deref(), Some("20"));
    }

    #[test]
    fn a_psql_script_keeps_its_casts_and_repeats_a_value() {
        let text = "\\echo locks\nSELECT pid::text, 'a:b' FROM pg_stat_activity\n\
                    WHERE datname = :'db' OR usename = :'db' OR pid = :pid;";
        let statement = one(text, Placeholder::Dollar);
        assert_eq!(statement.values, ["db", "pid"]);
        assert!(statement.sql.contains("pid::text, 'a:b'"));
        assert!(statement
            .sql
            .ends_with("datname = $1 OR usename = $1 OR pid = $2"));
        assert_eq!(
            one("SHOW work_mem;", Placeholder::Dollar).sql,
            "SHOW work_mem"
        );
    }

    #[test]
    fn what_is_not_a_plain_read_is_not_run() {
        let why = |text| read(text, Placeholder::Colon, &|_| None).not_run_because;
        assert_eq!(
            why("DELETE FROM t WHERE id = &id;"),
            Some(NotRun::NotOnlyReads)
        );
        assert_eq!(
            why("select 1 from dual;\ndrop table t;"),
            Some(NotRun::NotOnlyReads)
        );
        assert_eq!(
            why("select * from &table_name;"),
            Some(NotRun::AsksForAName)
        );
        assert_eq!(
            why("select * from &owner..orders;"),
            Some(NotRun::AsksForAName)
        );
        assert_eq!(
            why("select 1 from dual;\nhost rm x"),
            Some(NotRun::CallsOutside)
        );
        assert_eq!(
            why("@other.sql\nselect 1 from dual;"),
            Some(NotRun::CallsOutside)
        );
        assert_eq!(why("-- nothing\nset pages 0\n"), Some(NotRun::Empty));
    }

    #[test]
    fn commands_for_the_client_are_left_out_wherever_they_stand() {
        let text = "/*\n drop nothing: 'just words\n*/\nspool out.txt\nselect 1 from dual\n\n\
                    col x for a10\nselect 2 from dual;\nspool off\nexit";
        let script = read(text, Placeholder::Colon, &|_| None);
        assert_eq!(script.not_run_because, None, "{script:?}");
        assert_eq!(script.statements.len(), 2);
    }

    #[test]
    fn the_frame_of_a_transaction_is_left_out() {
        let text = "BEGIN TRANSACTION READ ONLY;\nSET LOCAL statement_timeout = '5s';\nSELECT 1;\nROLLBACK;";
        assert_eq!(one(text, Placeholder::Dollar).sql, "SELECT 1");
        for text in [
            "BEGIN; DELETE FROM t; COMMIT;",
            "SET ROLE postgres; SELECT 1;",
        ] {
            let script = read(text, Placeholder::Dollar, &|_| None);
            assert_eq!(script.not_run_because, Some(NotRun::NotOnlyReads), "{text}");
        }
    }

    #[test]
    fn two_reads_are_two_statements() {
        let script = read(
            "select 1 from dual;\n\nselect :x from dual",
            Placeholder::Colon,
            &|_| None,
        );
        assert_eq!(script.not_run_because, None);
        let values: Vec<usize> = script.statements.iter().map(|s| s.values.len()).collect();
        assert_eq!(values, [0, 1]);
    }

    #[test]
    fn a_called_script_may_only_shape_the_output() {
        let called = |name: &str| match name {
            "clears" => Some("clear columns\nset pages 50".to_string()),
            "purge" => Some("delete from t;".to_string()),
            "loop" => Some("@loop".to_string()),
            _ => None,
        };
        let why = |text: &str| read(text, Placeholder::Colon, &called).not_run_because;
        assert_eq!(why("@@clears\nselect 1 from dual;"), None);
        for other in ["purge", "loop", "unknown"] {
            let text = format!("@{other}\nselect 1 from dual;");
            assert_eq!(why(&text), Some(NotRun::CallsOutside), "{other}");
        }
    }

    #[test]
    fn psql_settings_give_a_value_its_default() {
        let text = "\\set ON_ERROR_STOP on\n\\set top 20\n\\prompt 'Database: ' db\n\
                    SELECT 1 FROM pg_database WHERE datname = :'db' LIMIT :top;";
        let script = read(text, Placeholder::Dollar, &|_| None);
        assert_eq!(script.not_run_because, None);
        assert_eq!(script.asks[0].about.as_deref(), Some("Database"));
        assert_eq!(script.asks[1].default.as_deref(), Some("20"));
        let shell = read("\\! rm x\nselect 1;", Placeholder::Dollar, &|_| None);
        assert_eq!(shell.not_run_because, Some(NotRun::CallsOutside));
    }
}
