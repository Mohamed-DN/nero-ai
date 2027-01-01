//! Checks one Oracle database, read only, and prints the reading as JSON.
//!
//! `nero-apid` starts this program for each check and ends it when the time is up. Oracle's
//! driver is a beta and waits without limit for a server that accepts a connection and then
//! stays silent, which is why it runs on its own.
//!
//! No query uses a view of the Diagnostics or Tuning Pack.

use jiff::Timestamp;
use nero_sentinel::collector::OracleCheck;
use nero_sentinel::fleet::{
    OracleContainer, OracleDetail, OracleInstance, OracleWait, ReplicationMode, TargetConfig,
    TargetReading, TargetState, TlsMode,
};
use nero_sentinel::script_run::{refused, BoundStatement, Table, MAX_ROWS as MAX_SCRIPT_ROWS};
use nero_sentinel::sql_guard::{inspect_sql, SqlGuardMode};
use oracledb::{
    Connection, FromDbValue, OracleIntervalDS, OracleIntervalYM, OracleTimestamp, Row, ToDbValue,
};
use std::time::{Duration, Instant};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const CALL_TIMEOUT: Duration = Duration::from_secs(5);
const SCRIPT_CALL_TIMEOUT: Duration = Duration::from_secs(15);
/// Leaves time to print what was measured before the caller gives up.
const LAST_QUERY_AT: Duration = Duration::from_secs(12);
const MAX_ROWS: usize = 50;

const IDENTITY_SQL: &str = "SELECT d.database_role AS database_role, d.log_mode AS log_mode, \
    d.cdb AS cdb, SYS_CONTEXT('USERENV', 'CON_ID') AS con_id, \
    (SELECT count(*) FROM session_privs p \
      WHERE p.privilege IN ('ALTER SYSTEM', 'ALTER USER', 'GRANT ANY ROLE', 'SYSDBA')) AS powers \
    FROM v$database d";

/// Without this setting a common account sees only the root, and the rest would look healthy.
const ALL_CONTAINERS_SQL: &str = "SELECT count(*) AS granted FROM dba_container_data c \
    WHERE c.username = USER AND c.default_attr = 'Y' AND c.all_containers = 'Y'";

const INSTANCES_SQL: &str = "SELECT i.instance_name AS name, i.status AS status \
    FROM gv$instance i ORDER BY i.inst_id";

const CONTAINERS_SQL: &str = "SELECT c.name AS name, c.open_mode AS open_mode \
    FROM v$containers c WHERE c.name <> 'PDB$SEED' ORDER BY c.con_id";

/// Row and table locks only: sessions also wait on each other for a moment in normal work.
const ACTIVITY_SQL: &str = "SELECT \
    (SELECT count(*) FROM gv$session s WHERE s.type = 'USER' AND s.state = 'WAITING' \
       AND s.blocking_session IS NOT NULL AND s.event LIKE 'enq:%' \
       AND s.wait_time_micro > 30000000) AS blocked, \
    (SELECT nvl(max(s.last_call_et), 0) FROM gv$session s \
       JOIN gv$transaction t ON t.inst_id = s.inst_id AND t.ses_addr = s.saddr \
      WHERE s.status = 'INACTIVE') AS idle_secs \
    FROM dual";

/// What user sessions are waiting for at this moment.
const WAITS_SQL: &str =
    "SELECT s.event AS event, s.wait_class AS wait_class, count(*) AS sessions \
    FROM gv$session s WHERE s.type = 'USER' AND s.state = 'WAITING' AND s.wait_class <> 'Idle' \
    GROUP BY s.event, s.wait_class ORDER BY count(*) DESC FETCH FIRST 5 ROWS ONLY";

/// Empty inside a pluggable database, where the limit of the instance is not visible.
const LIMITS_SQL: &str =
    "SELECT max(100 * r.current_utilization / to_number(trim(r.limit_value))) AS used \
    FROM gv$resource_limit r WHERE r.resource_name IN ('processes', 'sessions') \
      AND regexp_like(trim(r.limit_value), '^[1-9][0-9]*$')";

const MEMORY_SQL: &str = "SELECT (SELECT sum(g.value) FROM gv$sga g) AS sga, \
    (SELECT sum(p.value) FROM gv$pgastat p WHERE p.name = 'total PGA allocated') AS pga FROM dual";

/// The percentage counts the growth that the data files are still allowed. Undo and temporary
/// space are left out because Oracle reuses them.
const SPACE_SQL: &str = "SELECT (SELECT sum(f.bytes) FROM v$datafile f) AS bytes, \
    (SELECT max(m.used_percent) FROM cdb_tablespace_usage_metrics m \
       JOIN cdb_tablespaces t ON t.con_id = m.con_id AND t.tablespace_name = m.tablespace_name \
      WHERE t.contents = 'PERMANENT') AS tablespace FROM dual";

/// The fuller of the recovery area, without what Oracle can delete, and the ASM disk groups.
const STORAGE_SQL: &str = "SELECT \
    (SELECT max(100 * (r.space_used - r.space_reclaimable) / r.space_limit) \
       FROM v$recovery_file_dest r WHERE r.space_limit > 0) AS recovery, \
    (SELECT max(100 * (1 - g.free_mb / g.total_mb)) \
       FROM v$asm_diskgroup g WHERE g.total_mb > 0) AS asm FROM dual";

const DESTINATIONS_SQL: &str = "SELECT \
    count(CASE WHEN a.target = 'STANDBY' AND a.status <> 'INACTIVE' THEN 1 END) AS standbys, \
    count(CASE WHEN a.target = 'STANDBY' AND a.status NOT IN ('INACTIVE', 'VALID') THEN 1 END) AS failed_standbys, \
    count(CASE WHEN a.target <> 'STANDBY' AND a.status IN ('ERROR', 'FULL', 'DISABLED') THEN 1 END) AS failed_archives \
    FROM v$archive_dest a";

const STANDBY_SQL: &str = "SELECT \
    (SELECT max(extract(day FROM to_dsinterval(s.value)) * 86400 \
              + extract(hour FROM to_dsinterval(s.value)) * 3600 \
              + extract(minute FROM to_dsinterval(s.value)) * 60 \
              + extract(second FROM to_dsinterval(s.value))) \
       FROM v$dataguard_stats s WHERE s.name = 'apply lag') AS lag_secs, \
    (SELECT count(*) FROM gv$dataguard_process m WHERE m.name LIKE 'MRP%') AS appliers FROM dual";

/// Large means 100 GiB, and tables under 10,000 rows are not worth a statistics warning.
/// Oracle's own accounts are left out.
const TABLES_SQL: &str = "SELECT \
    (SELECT count(*) FROM cdb_segments s JOIN cdb_users u ON u.con_id = s.con_id AND u.username = s.owner \
      WHERE s.segment_type = 'TABLE' AND s.bytes >= 107374182400 AND u.oracle_maintained = 'N') AS large, \
    (SELECT count(*) FROM cdb_tables t JOIN cdb_users u ON u.con_id = t.con_id AND u.username = t.owner \
       JOIN cdb_segments s ON s.con_id = t.con_id AND s.owner = t.owner \
        AND s.segment_name = t.table_name AND s.segment_type = 'TABLE' \
      WHERE t.last_analyzed IS NULL AND t.temporary = 'N' AND s.bytes >= 1048576 \
        AND u.oracle_maintained = 'N') AS unanalyzed FROM dual";

/// Statements that differ only in their literals, each kept more than 100 times in memory.
const LITERALS_SQL: &str = "SELECT count(*) AS statements FROM (\
    SELECT q.force_matching_signature FROM v$sqlstats q \
     WHERE q.force_matching_signature <> 0 \
       AND q.force_matching_signature <> q.exact_matching_signature \
     GROUP BY q.force_matching_signature HAVING count(*) > 100)";

fn main() {
    let answer = match serde_json::from_reader(std::io::stdin()) {
        Ok(OracleCheck {
            script: Some(ref statements),
            ref config,
            ref password,
            ref wallet_dir,
            change,
        }) => serde_json::to_string(
            &connect(config, password, wallet_dir.as_deref())
                .map_err(|e| e.to_string())
                .and_then(|connection| {
                    if change {
                        Ok(run_change(&connection, statements))
                    } else {
                        run_script(&connection, statements)
                    }
                }),
        ),
        Ok(check) => serde_json::to_string(&collect(&check)),
        Err(e) => serde_json::to_string(&TargetReading::not_checked(format!(
            "the request cannot be read: {e}"
        ))),
    };
    match answer {
        Ok(json) => println!("{json}"),
        Err(e) => {
            eprintln!("the answer cannot be written: {e}");
            std::process::exit(1);
        }
    }
}

/// Why there is no connection.
enum NoConnection {
    NotReady(String),
    Refused(String),
}

impl std::fmt::Display for NoConnection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (Self::NotReady(e) | Self::Refused(e)) = self;
        f.write_str(e)
    }
}

fn connect(
    target: &TargetConfig,
    password: &str,
    wallet_dir: Option<&str>,
) -> Result<Connection, NoConnection> {
    let descriptor = descriptor(target).map_err(NoConnection::NotReady)?;
    let user = target.username.as_deref().unwrap_or_default();
    let mut config = oracledb::Config::default()
        .set_credentials(user, password)
        .set_transport_connect_timeout(Some(CONNECT_TIMEOUT));
    if let Some(wallet) = wallet_dir {
        config = config.set_wallet_location(wallet);
    }
    config
        .set_program("nero-sentinel")
        .and_then(|c| c.set_connect_string(&descriptor))
        .and_then(oracledb::connect)
        .map_err(|e| NoConnection::Refused(describe(&e)))
}

fn read_only(connection: &Connection, limit: Duration) -> Result<(), String> {
    connection
        .set_call_timeout(Some(limit))
        .and_then(|()| connection.execute("SET TRANSACTION READ ONLY", &[]))
        .map(drop)
        .map_err(|e| format!("read-only session: {}", describe(&e)))
}

/// One statement that fails does not stop those after it.
fn run_script(
    connection: &Connection,
    statements: &[BoundStatement],
) -> Result<Vec<Table>, String> {
    read_only(connection, SCRIPT_CALL_TIMEOUT)?;
    Ok(statements
        .iter()
        .map(|statement| match refused(&statement.sql) {
            Some(reason) => Table::failed(reason),
            None => {
                read_table(connection, statement).unwrap_or_else(|e| Table::failed(describe(&e)))
            }
        })
        .collect())
}

/// Stops at the first statement that fails, and takes back what was not committed yet.
fn run_change(connection: &Connection, statements: &[BoundStatement]) -> Vec<Table> {
    let mut tables = Vec::with_capacity(statements.len());
    for statement in statements {
        let values: Vec<&dyn ToDbValue> = statement.values.iter().map(|v| v as _).collect();
        if let Err(e) = connection.execute(&statement.sql, &values) {
            tables.push(Table::failed(describe(&e)));
            // The connection closes next, which takes it back as well.
            let _ = connection.rollback();
            return tables;
        }
        tables.push(Table::default());
    }
    if let (Err(e), Some(last)) = (connection.commit(), tables.last_mut()) {
        last.error = Some(describe(&e));
    }
    tables
}

fn read_table(
    connection: &Connection,
    statement: &BoundStatement,
) -> Result<Table, oracledb::Error> {
    let values: Vec<&dyn ToDbValue> = statement.values.iter().map(|v| v as _).collect();
    let mut table = Table::default();
    for row in connection
        .query(&statement.sql, &values)?
        .take(MAX_SCRIPT_ROWS + 1)
    {
        let row = row?;
        if table.columns.is_empty() {
            table.columns = row.columns().iter().map(|c| c.name().to_string()).collect();
        }
        table.push((0..row.columns().len()).map(|i| cell(&row, i)).collect());
    }
    Ok(table)
}

/// A value as text. What cannot be shown says so, because an empty cell means NULL.
fn cell(row: &Row, index: usize) -> Option<String> {
    fn text<'a, T: FromDbValue<'a> + ToString>(row: &'a Row, index: usize) -> Option<String> {
        row.get::<T>(index).ok().map(|v| v.to_string())
    }
    if let Ok(value) = row.get::<Option<String>>(index) {
        return value;
    }
    text::<OracleTimestamp>(row, index)
        .or_else(|| text::<f64>(row, index))
        .or_else(|| text::<f32>(row, index))
        .or_else(|| text::<bool>(row, index))
        .or_else(|| text::<OracleIntervalDS>(row, index))
        .or_else(|| text::<OracleIntervalYM>(row, index))
        .or_else(|| {
            row.get::<Vec<u8>>(index)
                .ok()
                .map(|b| b.iter().map(|b| format!("{b:02X}")).collect())
        })
        .or_else(|| Some("(not shown)".to_string()))
}

fn collect(check: &OracleCheck) -> TargetReading {
    let started = Instant::now();
    let connection = match connect(&check.config, &check.password, check.wallet_dir.as_deref()) {
        Ok(connection) => connection,
        Err(NoConnection::NotReady(e)) => return TargetReading::not_checked(e),
        Err(NoConnection::Refused(e)) => return TargetReading::offline(e),
    };
    let mut session = Session {
        connection,
        started,
        problems: Vec::new(),
    };
    let mut reading = session.read();
    reading.problems = session.problems;
    reading
}

/// Each value is checked first, so none can add a parameter of its own.
fn descriptor(config: &TargetConfig) -> Result<String, String> {
    let service = config
        .database
        .as_deref()
        .ok_or("Oracle needs the service name in the database field")?;
    let service_ok = service.len() <= 128
        && service
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'$' | b'#'));
    if !service_ok {
        return Err("the service name has characters that are not allowed".to_string());
    }
    config.validate().map_err(|e| e.to_string())?;
    let protocol = match config.tls {
        TlsMode::Require => "tcps",
        TlsMode::Disable => "tcp",
    };
    Ok(format!(
        "(DESCRIPTION=(ADDRESS=(PROTOCOL={protocol})(HOST={})(PORT={}))\
         (CONNECT_DATA=(SERVICE_NAME={service}))(SECURITY=(SSL_SERVER_DN_MATCH=yes)))",
        config.host, config.port
    ))
}

struct Session {
    connection: Connection,
    started: Instant,
    problems: Vec<String>,
}

impl Session {
    /// Runs one query. What fails becomes a problem of the reading.
    fn rows(&mut self, what: &str, sql: &str) -> Option<Vec<Row>> {
        let outcome = self.query(sql);
        outcome
            .map_err(|e| self.problems.push(format!("{what}: {e}")))
            .ok()
    }

    fn row(&mut self, what: &str, sql: &str) -> Option<Row> {
        self.rows(what, sql)?.into_iter().next()
    }

    fn query(&self, sql: &str) -> Result<Vec<Row>, String> {
        if self.started.elapsed() > LAST_QUERY_AT {
            return Err("skipped, the check was taking too long".to_string());
        }
        let verdict = inspect_sql(sql, SqlGuardMode::StrictReadOnly);
        if !verdict.allowed {
            return Err(format!("refused by the SQL guard: {}", verdict.reason));
        }
        self.connection
            .query(sql, &[])
            .and_then(|cursor| cursor.take(MAX_ROWS).collect::<Result<Vec<_>, _>>())
            .map_err(|e| describe(&e))
    }

    fn read(&mut self) -> TargetReading {
        let mut reading = TargetReading {
            state: TargetState::Online,
            checked_at: Some(Timestamp::now()),
            ..TargetReading::default()
        };
        if let Err(e) = read_only(&self.connection, CALL_TIMEOUT) {
            self.problems.push(e);
            return reading;
        }
        reading.version = self.connection.version().ok().map(|v| v.to_string());
        let Some(identity) = self.row("identity", IDENTITY_SQL) else {
            self.problems.push(
                "the account needs the SELECT_CATALOG_ROLE role: nothing else is measured"
                    .to_string(),
            );
            return reading;
        };
        reading.account_is_superuser = number(&identity, "powers").map(|n| n > 0.0);
        let in_root = text(&identity, "cdb").as_deref() == Some("YES")
            && number(&identity, "con_id") == Some(1.0);
        if in_root {
            let granted = self
                .row("containers", ALL_CONTAINERS_SQL)
                .and_then(|row| number(&row, "granted"));
            if granted == Some(0.0) {
                self.problems.push(
                    "only the root is visible: run ALTER USER ... SET CONTAINER_DATA = ALL CONTAINER = CURRENT"
                        .to_string(),
                );
                return reading;
            }
        }

        if let Some(row) = self.row("activity", ACTIVITY_SQL) {
            reading.blocked_sessions = count(&row, "blocked");
            reading.longest_idle_in_transaction_secs = whole(&row, "idle_secs");
        }
        if let Some(row) = self.row("limits", LIMITS_SQL) {
            reading.connections_used_percent = number(&row, "used");
        }
        if let Some(row) = self.row("space", SPACE_SQL) {
            reading.database_bytes = whole(&row, "bytes");
            reading.max_tablespace_percent = number(&row, "tablespace");
        }
        if let Some(row) = self.row("storage", STORAGE_SQL) {
            reading.storage_used_percent = [number(&row, "recovery"), number(&row, "asm")]
                .into_iter()
                .flatten()
                .reduce(f64::max);
        }
        self.read_replication(&identity, &mut reading);
        if let Some(row) = self.row("tables", TABLES_SQL) {
            reading.non_partitioned_large_tables = count(&row, "large");
            reading.tables_without_statistics = count(&row, "unanalyzed");
        }
        if let Some(row) = self.row("literals", LITERALS_SQL) {
            reading.bind_variable_issues = count(&row, "statements");
        }
        reading.oracle = Some(self.read_detail(&identity));
        reading
    }

    fn read_replication(&mut self, identity: &Row, reading: &mut TargetReading) {
        let Some(row) = self.row("archiving", DESTINATIONS_SQL) else {
            return;
        };
        let archives = text(identity, "log_mode").is_some_and(|m| m != "NOARCHIVELOG");
        reading.archiving_failing =
            number(&row, "failed_archives").map(|failed| archives && failed > 0.0);
        if text(identity, "database_role").as_deref() == Some("PRIMARY") {
            if number(&row, "standbys") == Some(0.0) {
                reading.replication_mode = Some(ReplicationMode::None);
                return;
            }
            // The lag is known only to the standby, which can be registered too.
            reading.replication_mode = Some(ReplicationMode::OracleDataGuard);
            reading.replication_up = number(&row, "failed_standbys").map(|failed| failed == 0.0);
        } else if let Some(row) = self.row("standby", STANDBY_SQL) {
            reading.replication_mode = Some(ReplicationMode::OracleDataGuard);
            reading.replication_lag_seconds = whole(&row, "lag_secs");
            reading.replication_up = number(&row, "appliers").map(|n| n > 0.0);
        }
    }

    fn read_detail(&mut self, identity: &Row) -> OracleDetail {
        let mut list = |what, sql| self.rows(what, sql).unwrap_or_default();
        let named = |row: &Row, name| text(row, name).unwrap_or_default();
        let instances = list("instances", INSTANCES_SQL)
            .iter()
            .map(|row| OracleInstance {
                name: named(row, "name"),
                status: named(row, "status"),
            })
            .collect();
        let containers = list("containers", CONTAINERS_SQL)
            .iter()
            .map(|row| OracleContainer {
                name: named(row, "name"),
                open_mode: named(row, "open_mode"),
            })
            .collect();
        let waits = list("waits", WAITS_SQL)
            .iter()
            .map(|row| OracleWait {
                event: named(row, "event"),
                wait_class: named(row, "wait_class"),
                sessions: count(row, "sessions").unwrap_or(0),
            })
            .collect();
        let memory = self.row("memory", MEMORY_SQL);
        OracleDetail {
            role: text(identity, "database_role"),
            instances,
            containers,
            waits,
            sga_bytes: memory.as_ref().and_then(|row| whole(row, "sga")),
            pga_bytes: memory.as_ref().and_then(|row| whole(row, "pga")),
        }
    }
}

fn text(row: &Row, name: &str) -> Option<String> {
    row.get::<Option<String>>(name).ok().flatten()
}

fn number(row: &Row, name: &str) -> Option<f64> {
    row.get::<Option<f64>>(name).ok().flatten().or_else(|| {
        // SYS_CONTEXT answers with text.
        text(row, name)?.parse().ok()
    })
}

fn whole(row: &Row, name: &str) -> Option<u64> {
    number(row, name).map(|n| n.max(0.0) as u64)
}

fn count(row: &Row, name: &str) -> Option<u32> {
    number(row, name).map(|n| n.max(0.0) as u32)
}

/// Each cause in turn, by its first line: Oracle adds a help address after it.
fn describe(error: &oracledb::Error) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut next: Option<&dyn std::error::Error> = Some(error);
    while let Some(cause) = next {
        let message = cause.to_string();
        let line = message.lines().next().unwrap_or_default().to_string();
        if !parts.iter().any(|p| p.contains(&line)) {
            parts.push(line);
        }
        next = cause.source();
    }
    parts.join(": ").chars().take(300).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATEMENTS: &[&str] = &[
        IDENTITY_SQL,
        ALL_CONTAINERS_SQL,
        INSTANCES_SQL,
        CONTAINERS_SQL,
        ACTIVITY_SQL,
        WAITS_SQL,
        LIMITS_SQL,
        MEMORY_SQL,
        SPACE_SQL,
        STORAGE_SQL,
        DESTINATIONS_SQL,
        STANDBY_SQL,
        TABLES_SQL,
        LITERALS_SQL,
    ];

    fn target(value: serde_json::Value) -> TargetConfig {
        let mut base = serde_json::json!({
            "name": "orders", "engine": "oracle", "host": "db.example.com", "port": 1521,
            "environment": "lab", "database": "ORDERS", "username": "nero_monitor",
            "credential_ref": "ORDERS_DB"
        });
        for (key, v) in value.as_object().into_iter().flatten() {
            base[key] = v.clone();
        }
        serde_json::from_value(base).expect("target")
    }

    #[test]
    fn every_statement_passes_the_guard_and_needs_no_licensed_pack() {
        for sql in STATEMENTS {
            let verdict = inspect_sql(sql, SqlGuardMode::StrictReadOnly);
            assert!(verdict.allowed, "{:?}: {sql}", verdict.violations);
            let lower = sql.to_lowercase();
            for licensed in [
                "dba_hist",
                "cdb_hist",
                "active_session_history",
                "dba_addm",
                "dba_advisor",
                "dba_sqltune",
                "sql_monitor",
                "v$metric",
                "sysmetric",
                "awr",
            ] {
                assert!(!lower.contains(licensed), "{licensed}: {sql}");
            }
        }
    }

    #[test]
    fn a_value_cannot_add_a_connection_parameter() {
        let plain = descriptor(&target(serde_json::json!({"tls": "require"}))).expect("valid");
        assert!(plain.contains("(PROTOCOL=tcps)(HOST=db.example.com)(PORT=1521)"));
        assert!(plain.contains("(SERVICE_NAME=ORDERS)"));
        for bad in [
            serde_json::json!({"database": "X)(SERVER=DEDICATED"}),
            serde_json::json!({"database": "X Y"}),
            serde_json::json!({"database": null}),
            serde_json::json!({"host": "db)(PORT=22"}),
        ] {
            assert!(descriptor(&target(bad.clone())).is_err(), "{bad}");
        }
    }
}
