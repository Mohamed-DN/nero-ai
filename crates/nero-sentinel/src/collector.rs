//! Read-only collector for registered database targets.
//!
//! Three independent barriers keep a check from changing anything: every statement passes
//! [`sql_guard`](crate::sql_guard), the session is read-only on the server with short statement
//! and lock timeouts, and the account needs nothing beyond `pg_monitor` (PostgreSQL) or
//! `SELECT_CATALOG_ROLE` (Oracle).

use crate::fleet::{
    is_valid_credential_ref, DbEngine, ReplicationMode, TargetConfig, TargetReading, TargetState,
    TlsMode,
};
use crate::script_run::{BoundStatement, Table};
use crate::sql_guard::{inspect_sql, SqlGuardMode};
use jiff::Timestamp;
use rustls::pki_types::{pem::PemObject, CertificateDer};
use serde::{Deserialize, Serialize};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio_postgres::{Client, NoTls, Row};
use tokio_postgres_rustls::MakeRustlsConnect;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Upper bound for one whole check, so a stuck server never holds a collector slot.
const CHECK_TIMEOUT: Duration = Duration::from_secs(20);
const SESSION_OPTIONS: &str = "-c default_transaction_read_only=on -c statement_timeout=5000 \
                               -c lock_timeout=1000 -c search_path=pg_catalog";
const XID_SPACE: f64 = 2_147_483_648.0;

const IDENTITY_SQL: &str = "SELECT current_setting('server_version') AS version, \
    pg_is_in_recovery() AS standby, \
    current_setting('max_connections')::int4 AS max_connections, \
    (SELECT r.rolsuper FROM pg_roles r WHERE r.rolname = current_user) AS superuser, \
    pg_has_role(current_user, 'pg_monitor', 'USAGE') AS monitor";

/// A short wait for a lock is normal, so only waits over 30 seconds count as blocked.
const ACTIVITY_SQL: &str = "SELECT \
    count(*) FILTER (WHERE a.backend_type = 'client backend') AS clients, \
    (SELECT count(DISTINCT l.pid) FROM pg_locks l \
      WHERE NOT l.granted AND l.waitstart < now() - interval '30 seconds') AS blocked, \
    max(extract(epoch FROM now() - a.state_change)) \
      FILTER (WHERE a.state LIKE 'idle in transaction%')::float8 AS idle_secs \
    FROM pg_stat_activity a";

const CAPACITY_SQL: &str = "SELECT \
    sum(pg_database_size(d.oid))::int8 AS bytes, \
    max(greatest(age(d.datfrozenxid), mxid_age(d.datminmxid)))::int8 AS oldest \
    FROM pg_database d";

const PRIMARY_REPLICATION_SQL: &str = "SELECT \
    (SELECT count(*) FROM pg_stat_replication r WHERE r.state <> 'backup') AS replicas, \
    (SELECT max(extract(epoch FROM r.replay_lag))::float8 FROM pg_stat_replication r) AS lag_secs, \
    (SELECT count(*) FROM pg_replication_slots s WHERE NOT s.temporary) AS slots, \
    (SELECT count(*) FROM pg_replication_slots s WHERE NOT s.temporary AND NOT s.active) AS idle_slots";

const STANDBY_REPLICATION_SQL: &str = "SELECT \
    (SELECT count(*) FROM pg_stat_wal_receiver w WHERE w.status = 'streaming') AS receivers, \
    current_setting('primary_conninfo') <> '' AS streams, \
    CASE WHEN pg_last_wal_receive_lsn() = pg_last_wal_replay_lsn() THEN 0 \
         ELSE extract(epoch FROM now() - pg_last_xact_replay_timestamp()) END::float8 AS lag_secs";

const ARCHIVER_SQL: &str = "SELECT current_setting('archive_mode') <> 'off' \
      AND coalesce(a.last_failed_time > coalesce(a.last_archived_time, '-infinity'), false) AS failing \
    FROM pg_stat_archiver a";

/// Sizes come from `relpages`, which needs no lock on the tables. Only the connected database
/// is visible here. Large means 100 GiB; small tables are not worth a statistics warning.
const TABLES_SQL: &str = "SELECT \
    (SELECT count(*) FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
      WHERE c.relkind = 'r' AND NOT c.relispartition \
        AND n.nspname NOT IN ('pg_catalog', 'information_schema') \
        AND c.relpages::int8 * current_setting('block_size')::int8 >= 107374182400) AS large, \
    (SELECT count(*) FROM pg_stat_user_tables t \
      WHERE t.n_live_tup >= 10000 AND t.last_analyze IS NULL AND t.last_autoanalyze IS NULL) AS unanalyzed";

/// Looks up a registered secret by name: `NERO_SENTINEL_SECRET_<REF>` in the environment, then
/// the file `<REF>` in `NERO_SENTINEL_SECRETS_DIR`. The value never leaves this process except
/// to log in, and no error message contains it.
pub fn resolve_secret(reference: &str) -> Result<String, String> {
    if !is_valid_credential_ref(reference) {
        return Err("credential_ref is not valid".to_string());
    }
    if let Ok(value) = std::env::var(format!("NERO_SENTINEL_SECRET_{reference}")) {
        return Ok(value);
    }
    if let Some(dir) = env_path("NERO_SENTINEL_SECRETS_DIR") {
        if let Ok(value) = std::fs::read_to_string(dir.join(reference)) {
            return Ok(value.trim_end_matches(['\r', '\n']).to_string());
        }
    }
    Err(format!(
        "secret '{reference}' is not available on the server"
    ))
}

/// An empty variable counts as unset, as Compose files pass empty defaults.
fn env_path(name: &str) -> Option<std::path::PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from)
}

/// Checks one target. Never fails: what goes wrong becomes part of the reading.
pub async fn collect(config: &TargetConfig) -> TargetReading {
    match config.engine {
        DbEngine::Postgresql => {
            match tokio::time::timeout(CHECK_TIMEOUT, collect_postgres(config)).await {
                Ok(reading) => reading,
                Err(_) => TargetReading::offline(format!(
                    "no answer within {} seconds",
                    CHECK_TIMEOUT.as_secs()
                )),
            }
        }
        DbEngine::Oracle => collect_oracle(config).await,
        DbEngine::Valkey => TargetReading::not_checked("no collector for this engine yet"),
    }
}

/// One check, as `nero-oracle-collector` reads it from its standard input.
#[derive(Serialize, Deserialize)]
pub struct OracleCheck {
    pub config: TargetConfig,
    pub password: String,
    /// Directory of `ewallet.pem`, for a private certificate authority.
    pub wallet_dir: Option<String>,
    /// The statements of a script to run in place of the check.
    #[serde(default)]
    pub script: Option<Vec<BoundStatement>>,
    /// The operator said yes to a script that changes something.
    #[serde(default)]
    pub change: bool,
}

/// Runs the check in its own process, which ends when the time is up or this future is dropped.
async fn collect_oracle(config: &TargetConfig) -> TargetReading {
    let (program, check) = match oracle_request(config, None, false) {
        Ok(request) => request,
        Err(e) => return TargetReading::not_checked(e),
    };
    match tokio::time::timeout(CHECK_TIMEOUT, run_oracle_collector(&program, &check)).await {
        Ok(Ok(reading)) => reading,
        Ok(Err(e)) => TargetReading::not_checked(e),
        Err(_) => TargetReading::offline(format!(
            "no answer within {} seconds",
            CHECK_TIMEOUT.as_secs()
        )),
    }
}

fn oracle_request(
    config: &TargetConfig,
    script: Option<Vec<BoundStatement>>,
    change: bool,
) -> Result<(std::path::PathBuf, OracleCheck), String> {
    let reference = config
        .credential_ref
        .as_deref()
        .ok_or("Oracle needs the name of a secret")?;
    let check = OracleCheck {
        config: config.clone(),
        password: resolve_secret(reference)?,
        wallet_dir: oracle_wallet_dir(config.tls)?,
        script,
        change,
    };
    let program = oracle_collector_path().ok_or("nero-oracle-collector was not found")?;
    Ok((program, check))
}

/// Runs the statements of a script in the process of Oracle's driver.
pub(crate) async fn run_oracle_script(
    config: &TargetConfig,
    statements: Vec<BoundStatement>,
    change: bool,
) -> Result<Vec<Table>, String> {
    let (program, check) = oracle_request(config, Some(statements), change)?;
    run_oracle_collector::<Result<Vec<Table>, String>>(&program, &check).await?
}

/// Oracle's driver reads private authorities only from a file called `ewallet.pem`.
fn oracle_wallet_dir(tls: TlsMode) -> Result<Option<String>, String> {
    let Some(path) = env_path("NERO_SENTINEL_CA_FILE").filter(|_| tls == TlsMode::Require) else {
        return Ok(None);
    };
    if path.file_name().is_none_or(|name| name != "ewallet.pem") {
        return Err(
            "for Oracle, the file in NERO_SENTINEL_CA_FILE must be named ewallet.pem".into(),
        );
    }
    Ok(path.parent().map(|dir| dir.display().to_string()))
}

/// Installed next to this program unless `NERO_SENTINEL_ORACLE_COLLECTOR` names another place.
fn oracle_collector_path() -> Option<std::path::PathBuf> {
    env_path("NERO_SENTINEL_ORACLE_COLLECTOR").or_else(|| {
        let here = std::env::current_exe().ok()?;
        Some(here.with_file_name("nero-oracle-collector"))
    })
}

async fn run_oracle_collector<T: serde::de::DeserializeOwned>(
    program: &std::path::Path,
    check: &OracleCheck,
) -> Result<T, String> {
    let request = serde_json::to_vec(check).map_err(|e| e.to_string())?;
    // The password goes through the pipe: arguments and environment are visible to others.
    let mut child = tokio::process::Command::new(program)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("nero-oracle-collector cannot start: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        // A program that stopped early is explained by its exit status below.
        let _ = stdin.write_all(&request).await;
    }
    let output = child
        .wait_with_output()
        .await
        .map_err(|e| format!("nero-oracle-collector: {e}"))?;
    serde_json::from_slice(&output.stdout)
        .map_err(|_| format!("nero-oracle-collector stopped ({})", output.status))
}

async fn collect_postgres(config: &TargetConfig) -> TargetReading {
    match connect_postgres(config, SESSION_OPTIONS).await {
        // Dropping the client at the end of the check closes the connection task.
        Ok(client) => read_postgres(&client).await,
        Err(NoConnection::NotReady(e)) => TargetReading::not_checked(e),
        Err(NoConnection::Refused(e)) => TargetReading::offline(e),
    }
}

/// Why there is no connection.
#[derive(Debug, thiserror::Error)]
pub(crate) enum NoConnection {
    /// Something is missing on this side.
    #[error("{0}")]
    NotReady(String),
    /// The database did not let us in.
    #[error("{0}")]
    Refused(String),
}

pub(crate) async fn connect_postgres(
    config: &TargetConfig,
    session_options: &str,
) -> Result<Client, NoConnection> {
    let password = config
        .credential_ref
        .as_deref()
        .map(resolve_secret)
        .transpose()
        .map_err(NoConnection::NotReady)?;
    let mut pg = tokio_postgres::Config::new();
    pg.host(&config.host)
        .port(config.port)
        .user(config.username.as_deref().unwrap_or_default())
        .dbname(config.database.as_deref().unwrap_or("postgres"))
        .application_name("nero-sentinel")
        .options(session_options)
        .connect_timeout(CONNECT_TIMEOUT);
    if let Some(p) = password {
        pg.password(p);
    }
    let connected = match config.tls {
        TlsMode::Disable => {
            pg.ssl_mode(tokio_postgres::config::SslMode::Disable);
            pg.connect(NoTls).await.map(|(client, connection)| {
                tokio::spawn(connection);
                client
            })
        }
        TlsMode::Require => {
            let tls = tls_client_config().map_err(NoConnection::NotReady)?;
            pg.ssl_mode(tokio_postgres::config::SslMode::Require);
            pg.connect(MakeRustlsConnect::new(tls))
                .await
                .map(|(client, connection)| {
                    tokio::spawn(connection);
                    client
                })
        }
    };
    connected.map_err(|e| NoConnection::Refused(describe(&e)))
}

async fn read_postgres(client: &Client) -> TargetReading {
    let mut reading = TargetReading {
        state: TargetState::Online,
        checked_at: Some(Timestamp::now()),
        ..TargetReading::default()
    };
    let identity = match query_one(client, IDENTITY_SQL).await {
        Ok(row) => row,
        Err(e) => {
            reading.problems.push(format!("identity: {e}"));
            return reading;
        }
    };
    // Packagers append their own build after the version: "19.0 (Debian 19.0-2)".
    reading.version = column::<String>(&identity, "version")
        .and_then(|v| v.split_whitespace().next().map(str::to_string));
    reading.account_is_superuser = column(&identity, "superuser");
    let standby = column(&identity, "standby").unwrap_or(false);
    let max_connections: Option<i32> = column(&identity, "max_connections");

    match query_one(client, TABLES_SQL).await {
        Ok(row) => {
            reading.non_partitioned_large_tables = count(&row, "large");
            reading.tables_without_statistics = count(&row, "unanalyzed");
        }
        Err(e) => reading.problems.push(format!("tables: {e}")),
    }

    // Without pg_monitor these views answer with partial rows, which would read as good news.
    if column(&identity, "monitor") != Some(true) {
        reading.problems.push(
            "the account is not a member of pg_monitor: activity, capacity and replication are not measured"
                .to_string(),
        );
        return reading;
    }

    match query_one(client, ACTIVITY_SQL).await {
        Ok(row) => {
            reading.blocked_sessions = count(&row, "blocked");
            reading.longest_idle_in_transaction_secs =
                Some(seconds(column(&row, "idle_secs")).unwrap_or(0));
            if let (Some(clients), Some(max)) = (count(&row, "clients"), max_connections) {
                if max > 0 {
                    reading.connections_used_percent =
                        Some(100.0 * f64::from(clients) / f64::from(max));
                }
            }
        }
        Err(e) => reading.problems.push(format!("activity: {e}")),
    }

    match query_one(client, CAPACITY_SQL).await {
        Ok(row) => {
            reading.database_bytes =
                column::<i64>(&row, "bytes").and_then(|b| u64::try_from(b).ok());
            reading.wraparound_percent =
                column::<i64>(&row, "oldest").map(|age| 100.0 * age as f64 / XID_SPACE);
        }
        Err(e) => reading.problems.push(format!("capacity: {e}")),
    }

    let replication = if standby {
        query_one(client, STANDBY_REPLICATION_SQL).await.map(|row| {
            reading.replication_mode = Some(ReplicationMode::PgStreaming);
            reading.replication_lag_seconds = seconds(column(&row, "lag_secs"));
            // A standby fed only from a WAL archive has no receiver, and that is not a fault.
            if column(&row, "streams") == Some(true) {
                reading.replication_up = count(&row, "receivers").map(|n| n > 0);
            }
        })
    } else {
        query_one(client, PRIMARY_REPLICATION_SQL).await.map(|row| {
            let replicas = count(&row, "replicas").unwrap_or(0);
            let slots = count(&row, "slots").unwrap_or(0);
            if replicas == 0 && slots == 0 {
                reading.replication_mode = Some(ReplicationMode::None);
                return;
            }
            reading.replication_mode = Some(ReplicationMode::PgStreaming);
            // A replica that left is visible only through the slot it stopped using.
            reading.replication_up = count(&row, "idle_slots").map(|n| n == 0);
            // replay_lag is NULL when a replica is idle and fully caught up.
            reading.replication_lag_seconds =
                (replicas > 0).then(|| seconds(column(&row, "lag_secs")).unwrap_or(0));
        })
    };
    if let Err(e) = replication {
        reading.problems.push(format!("replication: {e}"));
    }

    match query_one(client, ARCHIVER_SQL).await {
        Ok(row) => reading.archiving_failing = column(&row, "failing"),
        Err(e) => reading.problems.push(format!("archiving: {e}")),
    }
    reading
}

async fn query_one(client: &Client, sql: &str) -> Result<Row, String> {
    let verdict = inspect_sql(sql, SqlGuardMode::StrictReadOnly);
    if !verdict.allowed {
        return Err(format!("refused by the SQL guard: {}", verdict.reason));
    }
    client.query_one(sql, &[]).await.map_err(|e| describe(&e))
}

fn column<T: for<'a> tokio_postgres::types::FromSql<'a>>(row: &Row, name: &str) -> Option<T> {
    row.try_get::<_, Option<T>>(name).ok().flatten()
}

fn count(row: &Row, name: &str) -> Option<u32> {
    column::<i64>(row, name).map(|n| u32::try_from(n.max(0)).unwrap_or(u32::MAX))
}

fn seconds(value: Option<f64>) -> Option<u64> {
    value.map(|s| s.max(0.0) as u64)
}

/// The server's own message when there is one, otherwise the chain of causes.
pub(crate) fn describe(error: &tokio_postgres::Error) -> String {
    let text = match error.as_db_error() {
        Some(db) => format!("{} ({})", db.message(), db.code().code()),
        None => {
            let mut text = error.to_string();
            let mut source = std::error::Error::source(error);
            while let Some(cause) = source {
                let cause_text = cause.to_string();
                if !text.contains(&cause_text) {
                    text = format!("{text}: {cause_text}");
                }
                source = cause.source();
            }
            text
        }
    };
    text.chars().take(300).collect()
}

/// Public certificate authorities, plus the PEM file in `NERO_SENTINEL_CA_FILE` for private ones.
pub(crate) fn tls_client_config() -> Result<rustls::ClientConfig, String> {
    let mut roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    if let Some(path) = env_path("NERO_SENTINEL_CA_FILE") {
        let certificates = CertificateDer::pem_file_iter(&path)
            .and_then(Iterator::collect::<Result<Vec<_>, _>>)
            .map_err(|e| format!("NERO_SENTINEL_CA_FILE cannot be read: {e}"))?;
        for certificate in certificates {
            roots
                .add(certificate)
                .map_err(|e| format!("NERO_SENTINEL_CA_FILE holds an invalid certificate: {e}"))?;
        }
    }
    // aws-lc-rs offers the hybrid post-quantum key exchange that *ring* lacks.
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    Ok(rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("TLS is not available: {e}"))?
        .with_root_certificates(roots)
        .with_no_client_auth())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_collector_statement_passes_the_guard() {
        for sql in [
            IDENTITY_SQL,
            ACTIVITY_SQL,
            CAPACITY_SQL,
            PRIMARY_REPLICATION_SQL,
            STANDBY_REPLICATION_SQL,
            ARCHIVER_SQL,
            TABLES_SQL,
        ] {
            let verdict = inspect_sql(sql, SqlGuardMode::StrictReadOnly);
            assert!(verdict.allowed, "{:?}: {sql}", verdict.violations);
        }
    }

    #[test]
    fn a_reference_cannot_name_another_variable_or_file() {
        assert!(resolve_secret("../NERO_ADMIN_TOKEN").is_err());
        assert!(resolve_secret("lower").is_err());
        let missing = resolve_secret("NOT_SET_ANYWHERE").expect_err("missing secret");
        assert!(missing.contains("NOT_SET_ANYWHERE"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_broken_oracle_collector_is_reported_without_the_password() {
        let config: TargetConfig = serde_json::from_value(serde_json::json!({
            "name": "orders", "engine": "oracle", "host": "db.example.com", "port": 1521,
            "environment": "lab", "database": "ORDERS", "username": "nero_monitor",
            "credential_ref": "ORDERS_DB"
        }))
        .expect("target");
        let check = OracleCheck {
            config,
            password: "s3cret-value".to_string(),
            wallet_dir: None,
            script: None,
            change: false,
        };
        for (program, expected) in [
            ("/nonexistent/collector", "cannot start"),
            ("/bin/false", "nero-oracle-collector"),
            ("/bin/true", "stopped"),
        ] {
            let error = run_oracle_collector::<TargetReading>(program.as_ref(), &check)
                .await
                .expect_err(program);
            assert!(error.contains(expected), "{error}");
            assert!(!error.contains("s3cret-value"));
        }
    }
}
