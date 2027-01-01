//! Runs the statements of a script that only reads (ADR-0037).
//!
//! Each statement goes through the SQL guard again here, just before it runs, and its values
//! travel apart from its text. PostgreSQL runs it in a transaction that is read only from the
//! start, Oracle in its own process after `SET TRANSACTION READ ONLY`.

use crate::collector::{connect_postgres, describe, run_oracle_script};
use crate::fleet::{DbEngine, TargetConfig};
use crate::script_values::{Placeholder, Statement};
use crate::sql_guard::{inspect_sql, SqlGuardMode};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::error::Error;
use std::time::Duration;
use tokio_postgres::types::private::BytesMut;
use tokio_postgres::types::{Format, IsNull, ToSql, Type};
use tokio_postgres::Client;

/// Rows shown for one statement.
pub const MAX_ROWS: usize = 200;
const MAX_CELL: usize = 2_000;
/// Statements of one script.
pub const MAX_STATEMENTS: usize = 60;
const MAX_VALUE: usize = 1_000;
/// Time for the whole script.
pub const SCRIPT_TIMEOUT: Duration = Duration::from_secs(60);
/// Time for a script that changes something. Building an index takes a while.
const CHANGE_TIMEOUT: Duration = Duration::from_secs(1_800);
const CHANGE_OPTIONS: &str = "-c statement_timeout=1790000 -c lock_timeout=5000";
const SESSION_OPTIONS: &str = "-c default_transaction_read_only=on -c statement_timeout=15000 \
                               -c lock_timeout=1000 -c search_path=pg_catalog,public";

/// A statement with the values that it needs, in the order of its placeholders.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoundStatement {
    pub sql: String,
    pub values: Vec<String>,
}

/// What one statement answered.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Table {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Option<String>>>,
    /// The statement had more rows than `MAX_ROWS`.
    pub more: bool,
    pub error: Option<String>,
}

impl Table {
    #[must_use]
    pub fn failed(error: impl Into<String>) -> Self {
        Self {
            error: Some(error.into()),
            ..Self::default()
        }
    }

    /// Adds a row, or notes that there are more than fit.
    pub fn push(&mut self, row: Vec<Option<String>>) {
        if self.rows.len() == MAX_ROWS {
            self.more = true;
        } else {
            self.rows
                .push(row.into_iter().map(|cell| cell.map(shorten)).collect());
        }
    }
}

fn shorten(cell: String) -> String {
    match cell.char_indices().nth(MAX_CELL) {
        Some((end, _)) => format!("{}…", &cell[..end]),
        None => cell,
    }
}

/// How the engine of a database writes a bound value. `None` when NERO runs no scripts on it.
#[must_use]
pub fn placeholder(engine: DbEngine) -> Option<Placeholder> {
    match engine {
        DbEngine::Postgresql => Some(Placeholder::Dollar),
        DbEngine::Oracle => Some(Placeholder::Colon),
        DbEngine::Valkey => None,
    }
}

/// Puts the values next to the statements. Fails on a value that is missing or too long.
pub fn bind(
    statements: &[Statement],
    values: &BTreeMap<String, String>,
) -> Result<Vec<BoundStatement>, String> {
    if statements.len() > MAX_STATEMENTS {
        return Err(format!(
            "the script has more than {MAX_STATEMENTS} statements"
        ));
    }
    statements
        .iter()
        .map(|statement| {
            let values = statement
                .values
                .iter()
                .map(|name| match values.get(name) {
                    Some(v) if v.len() > MAX_VALUE => {
                        Err(format!("the value '{name}' is too long"))
                    }
                    Some(v) if v.contains('\0') => Err(format!("the value '{name}' is not text")),
                    Some(v) => Ok(v.clone()),
                    None => Err(format!("the value '{name}' is missing")),
                })
                .collect::<Result<_, _>>()?;
            Ok(BoundStatement {
                sql: statement.sql.clone(),
                values,
            })
        })
        .collect()
}

/// Why the guard refuses a statement, if it does.
#[must_use]
pub fn refused(sql: &str) -> Option<String> {
    let verdict = inspect_sql(sql, SqlGuardMode::StrictReadOnly);
    (!verdict.allowed).then(|| format!("refused by the SQL guard: {}", verdict.reason))
}

/// Runs the statements one after the other. One that fails does not stop those after it.
pub async fn run(
    config: &TargetConfig,
    statements: Vec<BoundStatement>,
) -> Result<Vec<Table>, String> {
    if let Some(reason) = statements.iter().find_map(|s| refused(&s.sql)) {
        return Err(reason);
    }
    let work = async {
        match config.engine {
            DbEngine::Postgresql => {
                let client = connect_postgres(config, SESSION_OPTIONS)
                    .await
                    .map_err(|e| e.to_string())?;
                let mut tables = Vec::with_capacity(statements.len());
                for statement in &statements {
                    tables.push(one_read(&client, statement).await);
                }
                Ok(tables)
            }
            DbEngine::Oracle => run_oracle_script(config, statements.clone(), false).await,
            DbEngine::Valkey => Err("NERO runs no scripts on this engine".to_string()),
        }
    };
    tokio::time::timeout(SCRIPT_TIMEOUT, work)
        .await
        .unwrap_or_else(|_| {
            Err(format!(
                "no answer within {} seconds",
                SCRIPT_TIMEOUT.as_secs()
            ))
        })
}

/// Runs a script that changes something, after the operator's yes, with the account for changes.
/// It stops at the first statement that fails, which is then the last of the answer.
pub async fn change(
    config: &TargetConfig,
    statements: Vec<BoundStatement>,
) -> Result<Vec<Table>, String> {
    let config = config
        .for_changes()
        .ok_or("this database has no account for changes")?;
    let work = async {
        match config.engine {
            DbEngine::Postgresql => {
                let client = connect_postgres(&config, CHANGE_OPTIONS)
                    .await
                    .map_err(|e| e.to_string())?;
                let mut tables = Vec::new();
                for statement in &statements {
                    let values: Vec<AsText<'_>> =
                        statement.values.iter().map(|v| AsText(v)).collect();
                    let values: Vec<&(dyn ToSql + Sync)> = values.iter().map(|v| v as _).collect();
                    match client.execute(&statement.sql, &values).await {
                        Ok(_) => tables.push(Table::default()),
                        // Closing the connection takes back a transaction that is still open.
                        Err(e) => {
                            tables.push(Table::failed(describe(&e)));
                            break;
                        }
                    }
                }
                Ok(tables)
            }
            DbEngine::Oracle => run_oracle_script(&config, statements, true).await,
            DbEngine::Valkey => Err("NERO runs no scripts on this engine".to_string()),
        }
    };
    tokio::time::timeout(CHANGE_TIMEOUT, work)
        .await
        .unwrap_or_else(|_| {
            Err(format!(
                "stopped after {} minutes: look at the database before you run it again",
                CHANGE_TIMEOUT.as_secs() / 60
            ))
        })
}

async fn one_read(client: &Client, statement: &BoundStatement) -> Table {
    let table = match client.batch_execute("START TRANSACTION READ ONLY").await {
        Ok(()) => read_table(client, statement).await,
        Err(e) => Err(e),
    };
    let ended = client.batch_execute("ROLLBACK").await;
    match (table, ended) {
        (Ok(table), Ok(())) => table,
        (Err(e), _) | (_, Err(e)) => Table::failed(describe(&e)),
    }
}

/// The database itself turns every column into text, so each type reads as it does in psql.
async fn read_table(
    client: &Client,
    statement: &BoundStatement,
) -> Result<Table, tokio_postgres::Error> {
    let sql = statement.sql.trim().trim_end_matches(';');
    let prepared = client.prepare(sql).await?;
    let mut table = Table {
        columns: prepared
            .columns()
            .iter()
            .map(|c| c.name().to_string())
            .collect(),
        ..Table::default()
    };
    let values: Vec<AsText<'_>> = statement.values.iter().map(|v| AsText(v)).collect();
    let values: Vec<&(dyn ToSql + Sync)> = values.iter().map(|v| v as _).collect();
    // SHOW and EXPLAIN cannot stand inside another query, and answer in text by themselves.
    let first = sql.split_whitespace().next().unwrap_or_default();
    let wrapped = if ["SHOW", "EXPLAIN"]
        .iter()
        .any(|w| first.eq_ignore_ascii_case(w))
        || table.columns.is_empty()
    {
        None
    } else {
        let names: Vec<String> = (1..=table.columns.len()).map(|n| format!("c{n}")).collect();
        let texts: Vec<String> = names.iter().map(|n| format!("t.{n}::text")).collect();
        Some(format!(
            "SELECT {} FROM (\n{sql}\n) AS t({}) LIMIT {}",
            texts.join(", "),
            names.join(", "),
            MAX_ROWS + 1
        ))
    };
    let rows = match wrapped {
        Some(wrapped) => client.query(&wrapped, &values).await?,
        None => client.query(&prepared, &values).await?,
    };
    for row in rows {
        table.push((0..row.len()).map(|i| row.try_get(i).ok()).collect());
    }
    Ok(table)
}

/// A value sent as text, which the database reads as the type that the statement needs there.
#[derive(Debug)]
struct AsText<'a>(&'a str);

impl ToSql for AsText<'_> {
    fn to_sql(&self, _: &Type, out: &mut BytesMut) -> Result<IsNull, Box<dyn Error + Sync + Send>> {
        out.extend_from_slice(self.0.as_bytes());
        Ok(IsNull::No)
    }

    fn accepts(_: &Type) -> bool {
        true
    }

    fn encode_format(&self, _: &Type) -> Format {
        Format::Text
    }

    tokio_postgres::types::to_sql_checked!();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_or_endless_value_stops_the_script() {
        let statements = vec![Statement {
            sql: "SELECT $1".to_string(),
            values: vec!["owner".to_string()],
        }];
        let none = BTreeMap::new();
        assert!(bind(&statements, &none).is_err_and(|e| e.contains("owner")));
        let long = BTreeMap::from([("owner".to_string(), "x".repeat(MAX_VALUE + 1))]);
        assert!(bind(&statements, &long).is_err());
        let good = BTreeMap::from([("owner".to_string(), "APP".to_string())]);
        assert!(bind(&statements, &good).is_ok_and(|b| b[0].values == ["APP"]));
    }

    #[test]
    fn a_table_keeps_what_fits() {
        let mut table = Table::default();
        for _ in 0..=MAX_ROWS {
            table.push(vec![Some("à".repeat(MAX_CELL + 5)), None]);
        }
        assert!(table.more);
        assert_eq!(table.rows.len(), MAX_ROWS);
        assert!(table.rows[0][0]
            .as_ref()
            .is_some_and(|c| c.chars().count() == MAX_CELL + 1));
    }

    #[test]
    fn the_guard_looks_again_before_a_run() {
        assert!(refused("SELECT stats_reset FROM pg_stat_database").is_none());
        for acts in [
            "DELETE FROM accounts",
            "SELECT pg_terminate_backend(1)",
            "SELECT pg_cancel_backend(1)",
            "SELECT pg_reload_conf()",
            "SELECT pg_switch_wal()",
            "SELECT pg_read_file('x')",
            "SELECT pg_read_binary_file('x')",
            "SELECT pg_ls_dir('.')",
            "SELECT lo_export(1, 'x')",
            "SELECT lo_import('x')",
            "SELECT dblink_exec('x', 'y')",
            "SELECT * FROM dblink('x', 'y') AS t(a int)",
            "SELECT set_config('transaction_read_only', 'off', false)",
            "SELECT pg_stat_reset()",
            "SELECT pg_stat_statements_reset()",
            "SELECT nextval('s')",
            "SELECT pg_advisory_lock(1)",
            "SELECT pg_create_physical_replication_slot('x')",
            "SELECT pg_drop_replication_slot('x')",
            "SELECT pg_promote()",
            "SELECT pg_sleep(100)",
            "SELECT query_to_xml('DELETE FROM x', true, true, '')",
            "SELECT 1 INTO x",
            "SELECT * FROM t FOR UPDATE",
            "WITH d AS (DELETE FROM t RETURNING *) SELECT * FROM d",
            "EXPLAIN ANALYZE DELETE FROM t",
            "SELECT utl_http.request('http://x') FROM dual",
            "SELECT dbms_lock.sleep(1) FROM dual",
            "WITH FUNCTION f RETURN NUMBER IS BEGIN RETURN 1; END; SELECT f FROM dual",
            "SELECT httpuritype('http://x').getclob() FROM dual",
        ] {
            assert!(refused(acts).is_some(), "{acts}");
        }
    }
}
