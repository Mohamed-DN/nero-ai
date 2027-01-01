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
use nero_sentinel::script_run;
use nero_sentinel::script_values::{self, Placeholder};
use serde_json::json;
use std::collections::BTreeMap;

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
#[ignore = "needs an Oracle server"]
async fn a_script_runs_with_its_values_apart() {
    use_built_collector();
    let port = std::env::var("NERO_TEST_ORACLE_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .expect("NERO_TEST_ORACLE_PORT");
    let script = script_values::read(
        "SET LINESIZE 200\nACCEPT who CHAR PROMPT 'Which account? '\nSPOOL users.txt\n\
         SELECT username, user_id, created, CAST(NULL AS NUMBER) AS nothing, \
           CAST(1.5 AS BINARY_DOUBLE) AS half, INTERVAL '1' DAY AS one_day, HEXTORAW('0AFF') AS bytes, \
           TO_CLOB('long text') AS long_text \
         FROM dba_users WHERE username = UPPER('&who');\n\
         SELECT level FROM dual CONNECT BY level <= &&rows;\n\
         SELECT * FROM no_such_table;\n\
         SELECT name FROM v$database\n/\nSPOOL OFF\n",
        Placeholder::Colon,
        &|_| None,
    );
    assert_eq!(script.not_run_because, None, "{script:?}");
    let run = |who: &'static str, rows: &'static str| {
        let values = BTreeMap::from([
            ("who".to_string(), who.to_string()),
            ("rows".to_string(), rows.to_string()),
        ]);
        let bound = script_run::bind(&script.statements, &values).expect("values");
        async move { script_run::run(&target(port, "FREEPDB1", "TEST_ORACLE"), bound).await }
    };

    let tables = run("nero_monitor", "300").await.expect("answer");
    let first = &tables[0];
    assert_eq!(first.error, None);
    assert_eq!(first.columns[0], "USERNAME");
    let cells: Vec<_> = first.rows[0].iter().map(Option::as_deref).collect();
    assert_eq!(cells[0], Some("NERO_MONITOR"));
    assert!(cells[2].is_some_and(|c| c.starts_with("20")), "{cells:?}");
    assert_eq!(cells[3], None);
    assert_eq!(cells[4], Some("1.5"));
    assert!(cells[5].is_some_and(|c| c != "(not shown)"), "{cells:?}");
    assert_eq!(cells[6], Some("0AFF"));
    assert_eq!(cells[7], Some("long text"));
    assert!(tables[1].more && tables[1].rows.len() == script_run::MAX_ROWS);
    assert!(tables[2]
        .error
        .as_ref()
        .is_some_and(|e| e.contains("00942")));
    assert_eq!(tables[3].rows[0][0].as_deref(), Some("FREE"));

    let attack = run("x' OR '1'='1", "1").await.expect("answer");
    assert!(attack[0].rows.is_empty() && attack[0].error.is_none());
}

#[tokio::test]
#[ignore = "needs an Oracle server"]
async fn a_change_runs_only_with_its_own_account() {
    use_built_collector();
    let port = std::env::var("NERO_TEST_ORACLE_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .expect("NERO_TEST_ORACLE_PORT");
    let script = script_values::read(
        "CREATE TABLE nero_change_test (a NUMBER);\n\
         BEGIN\n  INSERT INTO nero_change_test VALUES (&n);\nEND;\n/\n\
         EXEC UPDATE nero_change_test SET a = a + 1\nCOMMIT;\n\
         INSERT INTO nero_change_test SELECT 1/(a - 8) FROM nero_change_test;\n\
         DROP TABLE nero_change_test;\n",
        Placeholder::Colon,
        &|_| None,
    );
    assert_eq!(
        script.not_run_because,
        Some(script_values::NotRun::NotOnlyReads)
    );
    let bound = |n: &str| {
        let values = BTreeMap::from([("n".to_string(), n.to_string())]);
        script_run::bind(&script.statements, &values).expect("values")
    };
    let mut config = target(port, "FREEPDB1", "TEST_ORACLE");
    assert!(script_run::change(&config, bound("7")).await.is_err());
    config.change_username = Some("nero_monitor".to_string());
    config.change_credential_ref = Some("TEST_ORACLE".to_string());
    let stopped = script_run::change(&config, bound("7"))
        .await
        .expect("answer");
    assert_eq!(stopped.len(), 5, "{stopped:?}");
    assert!(
        stopped[4]
            .error
            .as_ref()
            .is_some_and(|e| e.contains("01476")),
        "{stopped:?}"
    );
    let drop = vec![script_run::BoundStatement {
        sql: "DROP TABLE nero_change_test".to_string(),
        values: Vec::new(),
    }];
    let dropped = script_run::change(&config, drop).await.expect("answer");
    assert_eq!(dropped[0].error, None);
    let whole = script_run::change(&config, bound("1"))
        .await
        .expect("answer");
    assert!(
        whole.len() == 6 && whole.iter().all(|t| t.error.is_none()),
        "{whole:?}"
    );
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
