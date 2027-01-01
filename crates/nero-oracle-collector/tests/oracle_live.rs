//! Needs an Oracle Database Free container:
//!
//! ```text
//! docker run -d -p 1521:1521 -e ORACLE_PASSWORD=... -e APP_USER=nero_monitor \
//!   -e APP_USER_PASSWORD=... gvenzl/oracle-free:slim-faststart
//! docker exec <container> bash -c 'echo "GRANT SELECT_CATALOG_ROLE TO nero_monitor;" | \
//!   sqlplus -s "sys/...@localhost/FREEPDB1 as sysdba"'
//! NERO_TEST_ORACLE_PORT=1521 NERO_SENTINEL_SECRET_TEST_ORACLE=... \
//!   NERO_SENTINEL_SECRET_TEST_ORACLE_DBA=... \
//!   cargo test -p nero-oracle-collector -- --ignored
//! ```

use nero_sentinel::collector::{collect, resolve_secret};
use nero_sentinel::fleet::{ReplicationMode, TargetConfig, TargetState};
use nero_sentinel::notes::{NoteBook, NoteEngine};
use serde_json::json;

fn target(port: u16, service: &str, secret: &str) -> TargetConfig {
    serde_json::from_value(json!({
        "name": "oracle-live", "engine": "oracle", "host": "127.0.0.1", "port": port,
        "environment": "lab", "database": service, "username": "nero_monitor",
        "credential_ref": secret, "tls": "disable"
    }))
    .expect("target")
}

fn use_built_collector() {
    std::env::set_var(
        "NERO_SENTINEL_ORACLE_COLLECTOR",
        env!("CARGO_BIN_EXE_nero-oracle-collector"),
    );
}

#[tokio::test]
#[ignore = "needs an Oracle server"]
async fn reads_a_real_server() {
    use_built_collector();
    let port = std::env::var("NERO_TEST_ORACLE_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .expect("NERO_TEST_ORACLE_PORT");

    let reading = collect(&target(port, "FREEPDB1", "TEST_ORACLE")).await;
    assert_eq!(reading.state, TargetState::Online, "{reading:?}");
    assert!(reading.problems.is_empty(), "{:?}", reading.problems);
    assert!(reading.database_bytes.is_some_and(|b| b > 1_000_000));
    assert!(reading.max_tablespace_percent.is_some_and(|p| p > 0.0));
    assert_eq!(reading.blocked_sessions, Some(0));
    assert_eq!(reading.replication_mode, Some(ReplicationMode::None));
    assert_eq!(reading.account_is_superuser, Some(false));
    // The limit of the instance is not visible inside a pluggable database.
    assert_eq!(reading.connections_used_percent, None);
    let detail = reading.oracle.expect("detail");
    assert_eq!(detail.containers[0].name, "FREEPDB1");
    assert!(detail.sga_bytes.is_some_and(|b| b > 0));

    let missing = collect(&target(port, "NO_SUCH_SERVICE", "TEST_ORACLE")).await;
    assert_eq!(missing.state, TargetState::Offline);
    assert!(missing.error.is_some_and(|e| e.contains("12514")));
}

#[test]
#[ignore = "needs an Oracle server"]
fn every_statement_of_the_notes_runs() {
    let port = std::env::var("NERO_TEST_ORACLE_PORT").expect("NERO_TEST_ORACLE_PORT");
    let password = resolve_secret("TEST_ORACLE_DBA").expect("NERO_SENTINEL_SECRET_TEST_ORACLE_DBA");
    let connection = oracledb::Config::default()
        .set_credentials("system", &password)
        .set_connect_string(&format!("127.0.0.1:{port}/FREEPDB1"))
        .and_then(oracledb::connect)
        .expect("connection");
    let mut ran = 0;
    for note in NoteBook::default().list() {
        for (_, sql) in note
            .statements()
            .filter(|(engine, _)| *engine == NoteEngine::Oracle)
        {
            let rows = connection
                .query(sql, &[])
                .and_then(|cursor| cursor.take(20).collect::<Result<Vec<_>, _>>());
            assert!(rows.is_ok(), "{}: {sql}\n{:?}", note.name, rows.err());
            ran += 1;
        }
    }
    assert!(ran > 15, "{ran}");
}

#[tokio::test]
#[ignore = "takes 20 seconds"]
async fn a_silent_server_does_not_hold_the_check() {
    use_built_collector();
    std::env::set_var("NERO_SENTINEL_SECRET_TEST_SILENT", "unused");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("port");
    let port = listener.local_addr().expect("address").port();
    let reading = collect(&target(port, "X", "TEST_SILENT")).await;
    assert_eq!(reading.state, TargetState::Offline);
    assert!(reading.error.is_some_and(|e| e.contains("no answer")));
}
