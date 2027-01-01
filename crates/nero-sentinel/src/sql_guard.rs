//! Multi-Dialect Lexical/AST Read-Only SQL Safety Guard.
//!
//! Inspired by `sqlparser-rs` + `dbmcp` + `crystaldba/postgres-mcp`, replacing fragile
//! regex/substring checks with a true SQL lexical scanner that handles:
//! - `--` line comments and nested `/* ... */` block comments
//! - `'...'` string literals (with `''` escapes) and `"..."` quoted identifiers
//! - PostgreSQL `$tag$...$tag$` dollar-quoted literals
//!
//! Blocks stacked multi-statements, data-modifying CTEs (`WITH ... DELETE/UPDATE/INSERT`),
//! `SELECT ... INTO`, `FOR UPDATE`, and server-side RCE/filesystem primitives
//! (`COPY TO PROGRAM`, `pg_read_file`, `DBMS_SCHEDULER`, `UTL_FILE`, `ALTER SYSTEM`).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SqlGuardMode {
    /// Strict read-only diagnostic mode (`SELECT`, `WITH ... SELECT`, `EXPLAIN`, `SHOW`).
    StrictReadOnly,
    /// Sandbox tuning mode additionally allowing `hypopg_*` virtual index calls.
    HypoPgSimulation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SqlGuardVerdict {
    pub allowed: bool,
    pub mode: SqlGuardMode,
    pub statement_kind: String,
    pub reason: String,
    pub violations: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Word(String),
    /// Identifier written in double quotes: never a keyword, but it can still name a function.
    QuotedIdent(String),
    Semicolon,
    Other,
}

/// Validates that `sql` is a single safe query conforming to `mode`.
#[must_use]
pub fn inspect_sql(sql: &str, mode: SqlGuardMode) -> SqlGuardVerdict {
    let tokens = match tokenize_sql(sql) {
        Ok(t) => t,
        Err(msg) => {
            return SqlGuardVerdict {
                allowed: false,
                mode,
                statement_kind: "invalid".to_string(),
                reason: msg.clone(),
                violations: vec![msg],
            };
        }
    };

    // Strip optional trailing semicolons; any internal semicolon proves multi-statement smuggling.
    let mut trimmed = tokens;
    while matches!(trimmed.last(), Some(Token::Semicolon)) {
        trimmed.pop();
    }

    if trimmed.is_empty() {
        return deny(mode, "empty", "empty_sql_statement");
    }

    if trimmed.iter().any(|t| matches!(t, Token::Semicolon)) {
        return deny(mode, "multi_statement", "stacked_multi_statement_blocked");
    }

    let words: Vec<String> = trimmed
        .iter()
        .filter_map(|t| match t {
            Token::Word(w) => Some(w.to_ascii_uppercase()),
            _ => None,
        })
        .collect();

    if words.is_empty() {
        return deny(mode, "unknown", "no_executable_keywords");
    }

    let first = words[0].as_str();
    let mut violations = Vec::new();

    // 1. Top-level statement whitelist
    let allowed_root = matches!(first, "SELECT" | "WITH" | "EXPLAIN" | "SHOW");
    if !allowed_root {
        violations.push(format!("disallowed_root_statement:{first}"));
    }

    // 2. Block `EXPLAIN ANALYZE` in strict read-only mode (executes side-effecting statements/functions)
    if first == "EXPLAIN" && words.iter().any(|w| w == "ANALYZE" || w == "ANALYSE") {
        violations.push("explain_analyze_blocked_in_readonly".to_string());
    }

    // 3. Block ANY mutation / DDL / DCL keyword anywhere in the executable token stream
    // (defeats data-modifying CTEs like `WITH d AS (DELETE FROM t RETURNING *) SELECT * FROM d`).
    const FORBIDDEN_KEYWORDS: &[&str] = &[
        "INSERT",
        "UPDATE",
        "DELETE",
        "MERGE",
        "DROP",
        "ALTER",
        "TRUNCATE",
        "CREATE",
        "REPLACE",
        "GRANT",
        "REVOKE",
        "COPY",
        "VACUUM",
        "REINDEX",
        "CLUSTER",
        "LOCK",
        "CALL",
        "DO",
        "EXEC",
        "EXECUTE",
        "PREPARE",
        "DEALLOCATE",
        "SET",
        "RESET",
        "LISTEN",
        "NOTIFY",
        "DISCARD",
        "CHECKPOINT",
    ];
    for w in &words {
        if FORBIDDEN_KEYWORDS.contains(&w.as_str()) {
            push_unique(&mut violations, format!("forbidden_keyword:{w}"));
        }
    }

    // 4. Block `SELECT ... INTO` table creation and `FOR UPDATE` / `FOR SHARE` row locking
    for pair in words.windows(2) {
        if pair[0] == "FOR" && matches!(pair[1].as_str(), "UPDATE" | "SHARE" | "NO" | "KEY") {
            push_unique(&mut violations, "row_locking_clause_blocked".to_string());
        }
    }
    if words.iter().any(|w| w == "INTO") {
        push_unique(
            &mut violations,
            "select_into_table_creation_blocked".to_string(),
        );
    }

    // 5. Block server-side file, process, replication and dynamic-SQL functions (PostgreSQL and
    // Oracle). Quoted names are checked too: `"pg_read_file"(...)` is the same call.
    for t in &trimmed {
        let name = match t {
            Token::Word(w) | Token::QuotedIdent(w) => w.to_ascii_uppercase(),
            Token::Semicolon | Token::Other => continue,
        };
        if is_dangerous_function(&name) {
            push_unique(&mut violations, format!("dangerous_server_function:{name}"));
        }
        if mode == SqlGuardMode::StrictReadOnly && name.starts_with("HYPOPG_") {
            push_unique(
                &mut violations,
                format!("hypopg_requires_simulation_mode:{name}"),
            );
        }
    }

    if violations.is_empty() {
        SqlGuardVerdict {
            allowed: true,
            mode,
            statement_kind: first.to_ascii_lowercase(),
            reason: "verified_read_only_sql".to_string(),
            violations,
        }
    } else {
        SqlGuardVerdict {
            allowed: false,
            mode,
            statement_kind: first.to_ascii_lowercase(),
            reason: violations[0].clone(),
            violations,
        }
    }
}

/// Functions and packages that reach outside a plain read: files, other servers, other sessions,
/// WAL and replication control, or SQL passed as text.
fn is_dangerous_function(name: &str) -> bool {
    const EXACT: &[&str] = &[
        "PG_STAT_FILE",
        "PG_EXECUTE_SERVER_PROGRAM",
        "PG_TERMINATE_BACKEND",
        "PG_CANCEL_BACKEND",
        "PG_RELOAD_CONF",
        "PG_ROTATE_LOGFILE",
        "PG_PROMOTE",
        "PG_SWITCH_WAL",
        "PG_NOTIFY",
        "QUERY_TO_XML",
        "QUERY_TO_XMLSCHEMA",
        "QUERY_TO_XML_AND_XMLSCHEMA",
        "SET_CONFIG",
        "SETVAL",
        "NEXTVAL",
        "XP_CMDSHELL",
        "HTTPURITYPE",
    ];
    const PREFIXES: &[&str] = &[
        "PG_READ_",
        "PG_LS_",
        "PG_SLEEP",
        "PG_CREATE_",
        "PG_DROP_",
        "PG_COPY_",
        "PG_LOGICAL_",
        "PG_REPLICATION_ORIGIN_",
        "PG_REPLICATION_SLOT_",
        "PG_WAL_REPLAY_",
        "PG_BACKUP_",
        "PG_ADVISORY_",
        "PG_TRY_ADVISORY_",
        "PG_BUFFERCACHE_EVICT",
        "PG_PREWARM",
        "PG_LOG_",
        "PG_START_",
        "PG_STOP_",
        "PG_CLEAR_",
        "PG_RESTORE_",
        "LO_",
        "LOWRITE",
        "DBLINK",
        "UTL_",
    ];
    if name.starts_with("DBMS_") {
        // DBMS_XPLAN only formats plans; every other package can change state.
        return name != "DBMS_XPLAN";
    }
    // `pg_stat_reset`, `pg_stat_statements_reset`, but not the column `stats_reset`
    (name.starts_with("PG_") && name.contains("_RESET"))
        || EXACT.contains(&name)
        || PREFIXES.iter().any(|p| name.starts_with(p))
}

fn deny(mode: SqlGuardMode, kind: &str, reason: &str) -> SqlGuardVerdict {
    SqlGuardVerdict {
        allowed: false,
        mode,
        statement_kind: kind.to_string(),
        reason: reason.to_string(),
        violations: vec![reason.to_string()],
    }
}

fn push_unique(vec: &mut Vec<String>, item: String) {
    if !vec.contains(&item) {
        vec.push(item);
    }
}

/// Lexical scanner stripping comments & literals while preserving executable tokens.
fn tokenize_sql(sql: &str) -> Result<Vec<Token>, String> {
    let bytes = sql.as_bytes();
    let n = bytes.len();
    let mut i = 0usize;
    let mut tokens = Vec::new();
    let mut last_word_end = usize::MAX;

    while i < n {
        let c = bytes[i];

        // Whitespace
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }

        // Line comment `-- ... \n`
        if c == b'-' && i + 1 < n && bytes[i + 1] == b'-' {
            i += 2;
            while i < n && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }

        // Nested block comment `/* ... */`
        if c == b'/' && i + 1 < n && bytes[i + 1] == b'*' {
            i += 2;
            let mut depth = 1usize;
            while i + 1 < n && depth > 0 {
                if bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    // PostgreSQL nests block comments and Oracle does not, so the same text can
                    // hide code from one reader and show it to the other.
                    return Err("nested_block_comment_blocked".to_string());
                } else if bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            if depth > 0 {
                return Err("unterminated_block_comment".to_string());
            }
            continue;
        }

        // Single-quoted string literal `'...'` with `''` escape
        // (and backslash escapes when PostgreSQL's `E` prefix touches the quote)
        if c == b'\'' {
            let prefix = touching_word(&tokens, last_word_end, i);
            if matches!(prefix.as_deref(), Some("Q" | "NQ")) {
                return Err("oracle_q_quote_blocked".to_string());
            }
            let backslash_escapes = prefix.as_deref() == Some("E");
            i += 1;
            let mut closed = false;
            while i < n {
                if backslash_escapes && bytes[i] == b'\\' {
                    i += 2;
                } else if bytes[i] == b'\'' {
                    if i + 1 < n && bytes[i + 1] == b'\'' {
                        i += 2;
                    } else {
                        i += 1;
                        closed = true;
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            if !closed {
                return Err("unterminated_string_literal".to_string());
            }
            tokens.push(Token::Other);
            continue;
        }

        // Double-quoted identifier `"..."`
        if c == b'"' {
            if i > 0 && bytes[i - 1] == b'&' {
                return Err("unicode_escaped_identifier_blocked".to_string());
            }
            i += 1;
            let start = i;
            let mut closed = false;
            while i < n {
                if bytes[i] == b'"' {
                    if i + 1 < n && bytes[i + 1] == b'"' {
                        i += 2;
                    } else {
                        i += 1;
                        closed = true;
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            if !closed {
                return Err("unterminated_quoted_identifier".to_string());
            }
            tokens.push(Token::QuotedIdent(sql[start..i - 1].to_string()));
            continue;
        }

        // PostgreSQL dollar-quoted literal `$tag$...$tag$`
        if c == b'$' {
            if let Some((tag_end, tag)) = parse_dollar_tag(sql, i) {
                let search_from = tag_end;
                let Some(rel_close) = sql[search_from..].find(tag) else {
                    return Err("unterminated_dollar_quote".to_string());
                };
                i = search_from + rel_close + tag.len();
                tokens.push(Token::Other);
                continue;
            }
        }

        if c == b';' {
            tokens.push(Token::Semicolon);
            i += 1;
            continue;
        }

        if c.is_ascii_alphabetic() || c == b'_' {
            let start = i;
            i += 1;
            while i < n
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'$')
            {
                i += 1;
            }
            tokens.push(Token::Word(sql[start..i].to_string()));
            last_word_end = i;
            continue;
        }

        tokens.push(Token::Other);
        i += 1;
    }

    Ok(tokens)
}

/// Returns the upper-case word that ends exactly where a quote starts (`E'..'`, `q'[..]'`).
fn touching_word(tokens: &[Token], last_word_end: usize, quote_at: usize) -> Option<String> {
    match tokens.last() {
        Some(Token::Word(w)) if last_word_end == quote_at => Some(w.to_ascii_uppercase()),
        _ => None,
    }
}

fn parse_dollar_tag(sql: &str, start: usize) -> Option<(usize, &str)> {
    let bytes = sql.as_bytes();
    let mut j = start + 1;
    while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
        j += 1;
    }
    if j < bytes.len() && bytes[j] == b'$' {
        Some((j + 1, &sql[start..=j]))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_clean_diagnostic_select_and_cte_even_with_keyword_inside_string() {
        let sql = "WITH top_q AS (SELECT query, 'DROP TABLE fake' AS note FROM pg_stat_statements) SELECT * FROM top_q LIMIT 10;";
        let v = inspect_sql(sql, SqlGuardMode::StrictReadOnly);
        assert!(v.allowed, "expected allow, got {:?}", v.violations);
    }

    #[test]
    fn blocks_stacked_statement_writable_cte_and_server_rce() {
        assert!(!inspect_sql("SELECT 1; DROP TABLE users;", SqlGuardMode::StrictReadOnly).allowed);
        assert!(
            !inspect_sql(
                "WITH dead AS (DELETE FROM audit_events RETURNING *) SELECT * FROM dead",
                SqlGuardMode::StrictReadOnly
            )
            .allowed
        );
        assert!(
            !inspect_sql(
                "SELECT pg_read_file('/etc/passwd')",
                SqlGuardMode::StrictReadOnly
            )
            .allowed
        );
        assert!(!inspect_sql("EXPLAIN ANALYZE SELECT 1", SqlGuardMode::StrictReadOnly).allowed);
        assert!(
            !inspect_sql(
                "SELECT /* nested /* comment */ */ 1; TRUNCATE x",
                SqlGuardMode::StrictReadOnly
            )
            .allowed
        );
    }

    #[test]
    fn hypopg_only_allowed_in_simulation_mode() {
        let q = "SELECT * FROM hypopg_create_index('CREATE INDEX ON orders (customer_id)')";
        assert!(!inspect_sql(q, SqlGuardMode::StrictReadOnly).allowed);
        assert!(inspect_sql(q, SqlGuardMode::HypoPgSimulation).allowed);
    }

    #[test]
    fn reads_quotes_and_comments_the_way_the_servers_do() {
        for sql in [
            r#"SELECT "pg_read_file"('/etc/passwd')"#,
            r"SELECT E'\'' ; DROP TABLE users; --'",
            r#"SELECT U&"pg\005fread_file"('/etc/passwd')"#,
            "SELECT q'[']' , utl_http.request('x') , q'[']' FROM dual",
            "SELECT /* /* */ 1 -- */",
            "WITH a AS (SELECT 1 AS x) SELECT x INTO copied FROM a",
            "SELECT query_to_xml('DELETE FROM t', true, false, '')",
            "SELECT dbms_xmlgen.getxml('x') FROM dual",
            "SELECT pg_drop_replication_slot('s')",
        ] {
            let v = inspect_sql(sql, SqlGuardMode::StrictReadOnly);
            assert!(!v.allowed, "expected deny for {sql}");
        }
        for sql in [
            r"SELECT E'it\'s; DROP TABLE fine' AS note",
            r#"SELECT "Order"."update" FROM "Order""#,
            "SELECT * FROM TABLE(dbms_xplan.display_cursor)",
            "SELECT /* one comment */ 1",
        ] {
            let v = inspect_sql(sql, SqlGuardMode::StrictReadOnly);
            assert!(v.allowed, "expected allow for {sql}: {:?}", v.violations);
        }
    }
}
