//! Scripts and procedures of the operator, read from a folder and cut into parts to search.
//!
//! This module only reads text. What a script would do is judged by the SQL guard, so that a
//! proposal can say whether it changes a database. Nothing here runs one.

use crate::notes::NoteEngine;
use crate::sql_guard::{inspect_sql, SqlGuardMode};
use serde::{Deserialize, Serialize};

/// Larger files are data or exports, not procedures.
pub const MAX_FILE_BYTES: usize = 512 * 1024;
/// The form that answered most of 55 questions about 477 documents (ADR-0035).
const PROCEDURE_PART_CHARS: usize = 2_400;
/// A section or procedure shorter than this joins the next one.
const SMALL_SECTION_CHARS: usize = 500;
/// A script up to this length stays whole.
const WHOLE_SCRIPT_CHARS: usize = 6_000;
const SCRIPT_PART_CHARS: usize = 3_000;
const PURPOSE_CHARS: usize = 400;
const MAX_CONTEXT_CHARS: usize = 300;

/// Words that start a command of SQL*Plus or psql, which the server never sees.
const CLIENT_COMMANDS: [&str; 29] = [
    "set",
    "col",
    "column",
    "prompt",
    "spool",
    "define",
    "undefine",
    "def",
    "undef",
    "accept",
    "break",
    "compute",
    "clear",
    "ttitle",
    "btitle",
    "pause",
    "rem",
    "remark",
    "variable",
    "var",
    "print",
    "whenever",
    "show",
    "timing",
    "store",
    "repheader",
    "repfooter",
    "exit",
    "quit",
];

/// Commands of psql that touch neither the server nor a file.
const QUIET_PSQL: [&str; 14] = [
    "\\set", "\\unset", "\\pset", "\\echo", "\\qecho", "\\timing", "\\x", "\\if", "\\elif",
    "\\else", "\\endif", "\\prompt", "\\q", "\\quit",
];

/// Views that need the Oracle Diagnostics Pack or Tuning Pack.
const LICENSED: [&str; 7] = [
    "dba_hist_",
    "cdb_hist_",
    "active_session_history",
    "dbms_workload_repository",
    "dbms_addm",
    "dbms_sqltune",
    "sql_monitor",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PageKind {
    Script,
    Procedure,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    /// Where it stands: the headings above it, or the title of the script.
    pub context: String,
    pub text: String,
    pub first_line: usize,
    pub last_line: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    pub title: String,
    /// The comment at the top of a script, shortened. Its later parts do not say it themselves.
    pub purpose: String,
    pub kind: PageKind,
    pub engine: NoteEngine,
    /// For a script: false unless every statement is known to only read.
    pub only_reads: Option<bool>,
    /// It reads views that need a paid option of Oracle.
    pub licensed: bool,
    pub parts: Vec<Part>,
}

/// Reads one file. `None` when its name or content is not something to search.
#[must_use]
pub fn read_page(path: &str, text: &str) -> Option<Page> {
    let (stem, extension) = path.rsplit('/').next()?.rsplit_once('.')?;
    let kind = match extension.to_ascii_lowercase().as_str() {
        "sql" => PageKind::Script,
        "md" | "txt" => PageKind::Procedure,
        _ => return None,
    };
    let unfit = text.trim().is_empty() || text.len() > MAX_FILE_BYTES;
    if unfit || text.contains("PRIVATE KEY-----") {
        return None;
    }
    let text = &hide_passwords(text);
    let lines: Vec<&str> = text.lines().collect();
    let fallback = stem.replace(['_', '-'], " ");
    let (title, parts) = match kind {
        PageKind::Script => {
            let title = script_title(&lines).unwrap_or(fallback);
            let (blocks, limit) = if text.chars().count() <= WHOLE_SCRIPT_CHARS {
                (vec![Block::whole(&lines)], WHOLE_SCRIPT_CHARS)
            } else {
                (script_blocks(&lines, &title), SCRIPT_PART_CHARS)
            };
            let parts = cut(&blocks, &title, limit);
            (title, parts)
        }
        PageKind::Procedure => {
            let title = lines
                .iter()
                .find_map(|l| l.strip_prefix("# "))
                .map_or(fallback, clip);
            let parts = cut(&procedure_blocks(&lines), &title, PROCEDURE_PART_CHARS);
            (title, parts)
        }
    };
    let lower = text.to_lowercase();
    let purpose = match kind {
        PageKind::Script => top_comment(&lines).collect::<Vec<_>>().join(" "),
        PageKind::Procedure => String::new(),
    };
    Some(Page {
        title,
        purpose: purpose.chars().take(PURPOSE_CHARS).collect(),
        kind,
        engine: engine_of(path, &lower),
        only_reads: (kind == PageKind::Script).then(|| only_reads(text)),
        licensed: LICENSED.iter().any(|view| lower.contains(view)),
        parts,
    })
}

/// Puts `***` in place of what follows a word for a password. Variables such as `&pw`, `$PW` or
/// `<password>` stay: they say what to fill in.
fn hide_passwords(text: &str) -> String {
    const MARKS: [&str; 7] = [
        "identified by ",
        "password=",
        "password:",
        "password ",
        "passwd=",
        "pwd=",
        "secret=",
    ];
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        // Lower case of ASCII only, so that positions stay the same.
        let lower = line.to_ascii_lowercase();
        let mut done = 0;
        while let Some((at, mark)) = MARKS
            .iter()
            .filter_map(|m| lower[done..].find(m).map(|at| (done + at, *m)))
            .min()
        {
            let after = at + mark.len();
            let rest = &line[after..];
            let start = after + (rest.len() - rest.trim_start_matches([' ', '"', '\'']).len());
            let value = &line[start..];
            let length = value
                .find(|c: char| c.is_whitespace() || "\"';,)".contains(c))
                .unwrap_or(value.len());
            // `password ` in a sentence is followed by a word; a secret has more than letters.
            let told = mark != "password " || value[..length].chars().any(|c| c.is_ascii_digit());
            let literal =
                length > 0 && told && !value.starts_with(['&', '$', '<', '*', ':', '{', '%']);
            let next = if literal {
                out.push_str(&line[done..start]);
                out.push_str("***");
                start + length
            } else {
                out.push_str(&line[done..after]);
                after
            };
            done = next;
        }
        out.push_str(&line[done..]);
    }
    out
}

fn clip(text: &str) -> String {
    text.trim().chars().take(MAX_CONTEXT_CHARS).collect()
}

/// By what only one of the two has. A file that names both, or none, is for any.
fn engine_of(path: &str, lower: &str) -> NoteEngine {
    let any = |words: &[&str]| words.iter().any(|w| lower.contains(w));
    let path = path.to_lowercase();
    let oracle = path.contains("oracle")
        || any(&[
            "v$",
            "dba_",
            "sqlplus",
            "ora-0",
            "rman",
            "from dual",
            "asm_",
            "oracle",
        ]);
    let postgresql = path.contains("postgres") || any(&["pg_", "postgres", "psql", "autovacuum"]);
    match (oracle, postgresql) {
        (true, false) => NoteEngine::Oracle,
        (false, true) => NoteEngine::Postgresql,
        _ => NoteEngine::Any,
    }
}

/// Lines of the comment at the top, without the marks around them.
fn top_comment<'a>(lines: &'a [&str]) -> impl Iterator<Item = &'a str> {
    lines
        .iter()
        .take(30)
        .take_while(|l| l.trim().is_empty() || is_comment(l))
        .map(|l| {
            l.trim_matches(|c: char| c.is_whitespace() || "-/*=#".contains(c))
                .trim_start_matches("rem ")
                .trim_start_matches("REM ")
                .trim_start_matches("Title:")
                .trim()
        })
        .filter(|l| !l.is_empty())
}

/// The first comment that says something.
fn script_title(lines: &[&str]) -> Option<String> {
    top_comment(lines)
        .find(|l| l.chars().filter(|c| c.is_alphabetic()).count() >= 8)
        .map(clip)
}

fn is_comment(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with("--")
        || line.starts_with("/*")
        || line.starts_with('*')
        || line.to_ascii_lowercase().starts_with("rem")
}

/// Lines that belong together, with the headings above them.
struct Block {
    context: Option<String>,
    first: usize,
    lines: Vec<String>,
}

impl Block {
    fn whole(lines: &[&str]) -> Self {
        Self {
            context: None,
            first: 1,
            lines: lines.iter().map(|l| (*l).to_string()).collect(),
        }
    }

    fn chars(&self) -> usize {
        self.lines.iter().map(|l| l.chars().count() + 1).sum()
    }
}

/// A long script is cut where a procedure or function starts, then at blank lines.
fn script_blocks(lines: &[&str], title: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut current: Vec<String> = Vec::new();
    let (mut first, mut context) = (1, None);
    for (i, line) in lines.iter().enumerate() {
        let starts = routine(line);
        if starts.is_some() && !current.is_empty() {
            blocks.push(Block {
                context: context.clone(),
                first,
                lines: std::mem::take(&mut current),
            });
        }
        if let Some(name) = starts {
            context = Some(format!("{title} > {name}"));
        }
        if current.is_empty() {
            first = i + 1;
        }
        current.push((*line).to_string());
        let ends_unit = line.trim() == "/";
        if line.trim().is_empty() || ends_unit {
            blocks.push(Block {
                context: context.clone(),
                first,
                lines: std::mem::take(&mut current),
            });
        }
        if ends_unit {
            context = None;
        }
    }
    blocks.push(Block {
        context,
        first,
        lines: current,
    });
    blocks
}

/// The name of the procedure or function that starts on this line.
fn routine(line: &str) -> Option<String> {
    let code = line.split("--").next().unwrap_or_default();
    let mut words = code
        .split(|c: char| c.is_whitespace() || c == '(')
        .filter(|w| !w.is_empty())
        .skip_while(|w| {
            let word = w.to_ascii_lowercase();
            ["create", "or", "replace", "editionable", "noneditionable"].contains(&word.as_str())
        });
    let kind = words.next()?.to_ascii_lowercase();
    let name = words.next()?;
    // "PROCEDURE p;" in the head of a package only announces it.
    let announced = code.trim_end().ends_with(';');
    (["procedure", "function"].contains(&kind.as_str()) && !announced)
        .then(|| format!("{kind} {}", clip(name)))
}

/// A procedure is cut at headings, then at blank lines outside code.
fn procedure_blocks(lines: &[&str]) -> Vec<Block> {
    let mut blocks: Vec<Block> = Vec::new();
    let mut headings: Vec<(usize, String)> = Vec::new();
    let mut current: Vec<String> = Vec::new();
    let (mut first, mut in_code) = (1, false);
    let context = |headings: &[(usize, String)]| {
        let names: Vec<&str> = headings.iter().map(|(_, name)| name.as_str()).collect();
        Some(names.join(" > ")).filter(|c| !c.is_empty())
    };
    for (i, line) in lines.iter().enumerate() {
        let level = line.chars().take_while(|c| *c == '#').count();
        let heading = !in_code && (1..=6).contains(&level) && line[level..].starts_with(' ');
        if heading && !current.is_empty() {
            blocks.push(Block {
                context: context(&headings),
                first,
                lines: std::mem::take(&mut current),
            });
        }
        if heading {
            headings.retain(|(l, _)| *l < level);
            headings.push((level, clip(&line[level..])));
        }
        if current.is_empty() {
            first = i + 1;
        }
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
        }
        current.push((*line).to_string());
        if !in_code && line.trim().is_empty() {
            blocks.push(Block {
                context: context(&headings),
                first,
                lines: std::mem::take(&mut current),
            });
        }
    }
    blocks.push(Block {
        context: context(&headings),
        first,
        lines: current,
    });
    blocks
}

/// Joins blocks up to the size of a part. A block that is too long alone is cut by lines.
fn cut(blocks: &[Block], title: &str, limit: usize) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    let mut open: Option<Block> = None;
    let close = |block: Block, parts: &mut Vec<Part>| {
        let context = block.context.unwrap_or_else(|| title.to_string());
        let mut lines = Vec::new();
        let (mut chars, mut first) = (0, block.first);
        for (i, line) in block.lines.into_iter().enumerate() {
            let length = line.chars().count() + 1;
            if chars > 0 && chars + length > limit {
                push(parts, &context, &std::mem::take(&mut lines), first);
                (chars, first) = (0, block.first + i);
            }
            chars += length;
            // One line longer than a part is data, such as an encoded picture.
            lines.push(line.chars().take(limit).collect());
        }
        push(parts, &context, &lines, first);
    };
    for block in blocks {
        let joins = open.as_ref().is_some_and(|o| {
            let fits = o.chars() + block.chars() <= limit;
            fits && (o.context == block.context || o.chars() < SMALL_SECTION_CHARS)
        });
        match open.as_mut() {
            Some(o) if joins => {
                o.lines.extend(block.lines.iter().cloned());
                o.context.clone_from(&block.context);
            }
            _ => {
                if let Some(done) = open.take() {
                    close(done, &mut parts);
                }
                open = Some(Block {
                    context: block.context.clone(),
                    first: block.first,
                    lines: block.lines.clone(),
                });
            }
        }
    }
    if let Some(done) = open {
        close(done, &mut parts);
    }
    parts
}

fn push(parts: &mut Vec<Part>, context: &str, lines: &[String], first: usize) {
    let text = lines.join("\n");
    if text.chars().any(char::is_alphanumeric) {
        parts.push(Part {
            context: context.to_string(),
            text: text.trim_end().to_string(),
            first_line: first,
            last_line: first + lines.len().saturating_sub(1),
        });
    }
}

/// True only when every statement passes the guard. Anything unclear counts as a change.
fn only_reads(script: &str) -> bool {
    let mut server_lines = Vec::new();
    for line in script.lines() {
        let word = line
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .trim_end_matches(';')
            .to_ascii_lowercase();
        // `@` runs another file, `host` and `!` run a program, `\` is a command of psql.
        if QUIET_PSQL.contains(&word.as_str()) {
            continue;
        }
        let runs_more = line.trim_start().starts_with(['@', '!', '\\'])
            || line.contains("\\g")
            || ["host", "start", "exec", "execute", "ho"].contains(&word.as_str());
        if runs_more {
            return false;
        }
        if !CLIENT_COMMANDS.contains(&word.as_str()) {
            server_lines.push(line);
        }
    }
    let statements = statements(&server_lines.join("\n"));
    !statements.is_empty()
        && statements.iter().all(|sql| {
            opens_or_ends_a_read(sql) || inspect_sql(sql, SqlGuardMode::StrictReadOnly).allowed
        })
}

/// A transaction that is declared read only, and its end.
fn opens_or_ends_a_read(sql: &str) -> bool {
    let words: Vec<String> = sql.split_whitespace().map(str::to_lowercase).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    matches!(
        words[..],
        ["begin", "read", "only"]
            | ["begin" | "start" | "set", "transaction", "read", "only"]
            | ["rollback" | "commit"]
    )
}

/// Cuts at semicolons and at lines with a single slash, outside quotes and comments.
fn statements(script: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    for line in script.lines() {
        if quote.is_none() && line.trim() == "/" {
            found.push(std::mem::take(&mut current));
            continue;
        }
        let mut chars = line.chars().peekable();
        while let Some(c) = chars.next() {
            match quote {
                Some('*') if c == '*' && chars.peek() == Some(&'/') => {
                    chars.next();
                    quote = None;
                    current.push(' ');
                }
                Some('*') => {}
                Some(q) => {
                    current.push(c);
                    if c == q {
                        quote = None;
                    }
                }
                None if c == '-' && chars.peek() == Some(&'-') => break,
                None if c == '/' && chars.peek() == Some(&'*') => {
                    chars.next();
                    quote = Some('*');
                }
                None if c == ';' => found.push(std::mem::take(&mut current)),
                None => {
                    if c == '\'' || c == '"' {
                        quote = Some(c);
                    }
                    current.push(c);
                }
            }
        }
        current.push('\n');
    }
    found.push(current);
    found.retain(|s| !s.trim().is_empty());
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCRIPT: &str = "-- =====\n-- Sessions that wait for a lock\n-- =====\nSET LINESIZE 200\n\
        COL sid FOR 999\nPROMPT waiting; now\n\
        SELECT sid, 'a;b' FROM v$session -- who; waits\nWHERE blocking_session IS NOT NULL;\n\
        /* more; */\nSELECT 1 FROM dual\n/\n";

    #[test]
    fn a_script_says_what_it_is_for_and_whether_it_reads() {
        let page = read_page("locks/who_waits.sql", SCRIPT).expect("page");
        assert_eq!(page.title, "Sessions that wait for a lock");
        assert_eq!(page.engine, NoteEngine::Oracle);
        assert_eq!((page.only_reads, page.licensed), (Some(true), false));
        assert_eq!(page.parts.len(), 1);
        assert_eq!(page.parts[0].first_line, 1);
        assert_eq!(page.parts[0].last_line, 11);

        for change in [
            "SELECT 1 FROM dual;\nALTER SYSTEM KILL SESSION '1,2';",
            "@other.sql",
            "SELECT 1 FROM dual;\nHOST rm -rf x",
            "EXEC dbms_stats.gather_schema_stats('X')",
            "BEGIN\n  NULL;\nEND;\n/",
            "\\copy t to 'x'",
            "\\set a 1\nSELECT 'drop table t' \\gexec",
            "SET LINESIZE 10",
        ] {
            let page = read_page("x.sql", change).expect("page");
            assert_eq!(page.only_reads, Some(false), "{change}");
        }
        let read = read_page("a.sql", "\\set n 5\nBEGIN READ ONLY;\nSELECT 1;\nROLLBACK;");
        assert_eq!(read.expect("page").only_reads, Some(true));
        let history = read_page("a.sql", "SELECT * FROM dba_hist_snapshot;").expect("page");
        assert!(history.licensed);
    }

    #[test]
    fn a_written_password_is_hidden_and_a_variable_stays() {
        let hide = |text: &str| hide_passwords(text);
        for (text, hidden) in [
            (
                "CREATE USER a IDENTIFIED BY \"Secr3t!\" QUOTA",
                "CREATE USER a IDENTIFIED BY \"***\" QUOTA",
            ),
            ("password=abc; PWD='x y'", "password=***; PWD='*** y'"),
            ("identified by &pw;", "identified by &pw;"),
            ("export PGPASSWORD=$PW", "export PGPASSWORD=$PW"),
            ("the password is asked", "the password is asked"),
        ] {
            assert_eq!(hide(text), hidden);
        }
        assert!(read_page("k.md", "-----BEGIN PRIVATE KEY-----\nabc").is_none());
    }

    #[test]
    fn a_procedure_is_cut_at_its_headings_and_never_inside_code() {
        let filler = "Words that fill the section. ".repeat(30);
        let text = format!(
            "# Restore\nIntro.\n\n## Before\n{filler}\n\n### Space\n{filler}\n\n\
             ```bash\n# not a heading\n\ndf -h\n```\n\n## After\n{filler}\n"
        );
        let page = read_page("docs/restore.md", &text).expect("page");
        assert_eq!(page.title, "Restore");
        assert_eq!(page.only_reads, None);
        let contexts: Vec<_> = page.parts.iter().map(|p| p.context.as_str()).collect();
        assert_eq!(
            contexts,
            [
                "Restore > Before",
                "Restore > Before > Space",
                "Restore > After"
            ]
        );
        let code = &page.parts[1].text;
        assert!(code.contains("# not a heading\n\ndf -h\n```"), "{code}");
        assert_eq!(
            text.lines().nth(page.parts[2].first_line - 1),
            Some("## After")
        );
    }

    #[test]
    fn a_long_script_is_cut_at_its_procedures() {
        let body = "  -- a step that takes its time\n  NULL;\n\n".repeat(90);
        let text = format!(
            "-- Cleaning of old data\nCREATE OR REPLACE PROCEDURE clean(d NUMBER) IS\nBEGIN\n\
             {body}END;\n/\nCREATE FUNCTION old_rows RETURN NUMBER IS\nBEGIN\n{body}END;\n/\n\
             SELECT old_rows FROM dual;\n"
        );
        let page = read_page("clean.sql", &text).expect("page");
        let mut contexts: Vec<_> = page.parts.iter().map(|p| p.context.as_str()).collect();
        contexts.dedup();
        assert_eq!(
            contexts,
            [
                "Cleaning of old data > procedure clean",
                "Cleaning of old data > function old_rows",
                "Cleaning of old data"
            ]
        );
        assert!(page
            .parts
            .iter()
            .all(|p| p.text.chars().count() <= SCRIPT_PART_CHARS));
        assert_eq!(routine("  PROCEDURE announced(a NUMBER);"), None);
    }

    #[test]
    fn no_part_is_too_long_and_no_line_is_lost() {
        let text: String = (0..900).map(|i| format!("line {i} of a list\n")).collect();
        let page = read_page("list.md", &text).expect("page");
        assert!(page
            .parts
            .iter()
            .all(|p| p.text.chars().count() <= PROCEDURE_PART_CHARS));
        let joined: Vec<&str> = page.parts.iter().flat_map(|p| p.text.lines()).collect();
        assert_eq!(joined.len(), 900);
        for pair in page.parts.windows(2) {
            assert_eq!(pair[0].last_line + 1, pair[1].first_line);
        }
        let whole = "SELECT 1;\n\n".repeat(WHOLE_SCRIPT_CHARS / 11);
        assert_eq!(read_page("a.sql", &whole).expect("page").parts.len(), 1);
        assert!(read_page("picture.png", "x").is_none());
        assert!(read_page("empty.md", " \n").is_none());
    }
}
