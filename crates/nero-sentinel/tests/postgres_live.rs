//! Checks against a real PostgreSQL. Needs a superuser connection:
//! `NERO_TEST_PG_PORT=5432 NERO_SENTINEL_SECRET_TEST_ADMIN=... \
//!  cargo test -p nero-sentinel --test postgres_live -- --ignored`

use nero_sentinel::{
    collector::{collect, resolve_secret},
    fleet::{
        audit_database_5_pillars, ComplianceStatus, DatabaseAsset, DbEngine, TargetConfig,
        TargetState, TlsMode,
    },
    notes::{NoteBook, NoteEngine},
};
use tokio_postgres::NoTls;

fn target(username: &str, credential_ref: Option<&str>) -> TargetConfig {
    TargetConfig {
        name: "live".to_string(),
        engine: DbEngine::Postgresql,
        host: "127.0.0.1".to_string(),
        port: std::env::var("NERO_TEST_PG_PORT")
            .ok()
            .and_then(|p| p.parse().ok())
            .unwrap_or(5432),
        environment: "sandbox".to_string(),
        database: None,
        username: Some(username.to_string()),
        credential_ref: credential_ref.map(str::to_string),
        tls: TlsMode::Disable,
        gateway_ref: None,
        owner_contact: Some("ci".to_string()),
    }
}

#[tokio::test]
#[ignore = "needs a PostgreSQL server"]
async fn reads_a_real_server_with_each_kind_of_account() {
    let admin_password = resolve_secret("TEST_ADMIN").expect("NERO_SENTINEL_SECRET_TEST_ADMIN");
    let admin_target = target("postgres", Some("TEST_ADMIN"));
    let (admin, connection) = tokio_postgres::Config::new()
        .host(&admin_target.host)
        .port(admin_target.port)
        .user("postgres")
        .password(&admin_password)
        .dbname("postgres")
        .connect(NoTls)
        .await
        .expect("superuser connection");
    tokio::spawn(connection);
    admin
        .batch_execute(&format!(
            "DROP ROLE IF EXISTS sentinel_live_monitor; \
             DROP ROLE IF EXISTS sentinel_live_plain; \
             CREATE ROLE sentinel_live_monitor LOGIN PASSWORD '{admin_password}' IN ROLE pg_monitor; \
             CREATE ROLE sentinel_live_plain LOGIN PASSWORD '{admin_password}'"
        ))
        .await
        .expect("test roles");

    let monitor = target("sentinel_live_monitor", Some("TEST_ADMIN"));
    let reading = collect(&monitor).await;
    assert_eq!(reading.state, TargetState::Online, "{reading:?}");
    assert!(reading.problems.is_empty(), "{:?}", reading.problems);
    assert!(reading.version.is_some());
    assert!(reading.database_bytes.is_some_and(|b| b > 1_000_000));
    assert!(reading.connections_used_percent.is_some_and(|p| p > 0.0));
    assert!(reading.wraparound_percent.is_some());
    assert_eq!(reading.archiving_failing, Some(false));
    assert_eq!(reading.account_is_superuser, Some(false));
    // SQL cannot see the disk, and the reading must say so instead of guessing.
    assert_eq!(reading.storage_used_percent, None);
    let report = audit_database_5_pillars(&DatabaseAsset {
        config: monitor,
        reading,
    });
    assert_ne!(report.overall, ComplianceStatus::Unknown, "{report:?}");

    let plain = collect(&target("sentinel_live_plain", Some("TEST_ADMIN"))).await;
    assert_eq!(plain.state, TargetState::Online);
    assert_eq!(plain.connections_used_percent, None);
    assert!(plain.problems.iter().any(|p| p.contains("pg_monitor")));

    let superuser = collect(&admin_target).await;
    assert_eq!(superuser.account_is_superuser, Some(true));

    let no_password = collect(&target("sentinel_live_monitor", None)).await;
    assert_eq!(no_password.state, TargetState::Offline);

    let no_secret = collect(&target("sentinel_live_monitor", Some("TEST_MISSING"))).await;
    assert_eq!(no_secret.state, TargetState::Unknown);

    let mut encrypted = target("sentinel_live_monitor", Some("TEST_ADMIN"));
    encrypted.tls = TlsMode::Require;
    assert_eq!(
        collect(&encrypted).await.state,
        TargetState::Offline,
        "a server without a trusted certificate must be refused"
    );

    let mut closed = target("sentinel_live_monitor", Some("TEST_ADMIN"));
    closed.port = 1;
    let refused = collect(&closed).await;
    assert_eq!(refused.state, TargetState::Offline);
    assert!(
        !format!("{refused:?}{no_password:?}").contains(&admin_password),
        "no message may contain the password"
    );

    admin
        .batch_execute("DROP ROLE sentinel_live_monitor; DROP ROLE sentinel_live_plain")
        .await
        .expect("remove test roles");
}

#[tokio::test]
#[ignore = "needs a PostgreSQL server"]
async fn every_statement_of_the_notes_runs() {
    let (client, connection) = tokio_postgres::Config::new()
        .host("127.0.0.1")
        .port(target("postgres", None).port)
        .user("postgres")
        .password(resolve_secret("TEST_ADMIN").expect("NERO_SENTINEL_SECRET_TEST_ADMIN"))
        .dbname("postgres")
        .connect(NoTls)
        .await
        .expect("superuser connection");
    tokio::spawn(connection);
    client
        .batch_execute("SET statement_timeout = '10s'")
        .await
        .expect("timeout");
    let mut ran = 0;
    for note in NoteBook::default().list() {
        for (_, sql) in note
            .statements()
            .filter(|(e, _)| *e == NoteEngine::Postgresql)
        {
            let result = client.simple_query(sql).await;
            assert!(result.is_ok(), "{}: {sql}\n{:?}", note.name, result.err());
            ran += 1;
        }
    }
    assert!(ran > 10, "{ran}");
}
