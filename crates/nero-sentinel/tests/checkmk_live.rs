//! Needs a Checkmk site with at least one host that is down:
//!
//! ```text
//! docker run -d -p 8080:5000 -p 6557:6557 -e CMK_PASSWORD=... -e CMK_LIVESTATUS_TCP=on \
//!   checkmk/check-mk-raw:2.4.0-latest
//! docker exec <container> cat /omd/sites/cmk/etc/ssl/ca.pem > ca.pem
//! NERO_TEST_CHECKMK=127.0.0.1:8080 NERO_TEST_LIVESTATUS=127.0.0.1:6557 \
//!   NERO_SENTINEL_SECRET_TEST_CMK=... NERO_SENTINEL_CA_FILE=ca.pem \
//!   cargo test -p nero-sentinel --test checkmk_live -- --ignored
//! ```

use nero_sentinel::fleet::TargetState;
use nero_sentinel::monitors::{collect, MonitorConfig, MonitorReading};

async fn read(address: String, secret: &str) -> MonitorReading {
    let config: MonitorConfig = serde_json::from_value(serde_json::json!({
        "name": "live", "kind": "checkmk", "address": address,
        "username": "cmkadmin", "credential_ref": secret
    }))
    .expect("config");
    let reading = collect(&config).await;
    println!("{address}: {reading:#?}");
    reading
}

#[tokio::test]
#[ignore = "needs a Checkmk site"]
async fn both_ways_find_the_same_problems() {
    let web = std::env::var("NERO_TEST_CHECKMK").expect("NERO_TEST_CHECKMK");
    let livestatus = std::env::var("NERO_TEST_LIVESTATUS").expect("NERO_TEST_LIVESTATUS");

    let rest = read(format!("http://{web}/cmk"), "TEST_CMK").await;
    let live = read(format!("livestatus://{livestatus}/cmk"), "TEST_CMK").await;
    for reading in [&rest, &live] {
        assert_eq!(reading.state, TargetState::Online, "{:?}", reading.error);
        assert!(reading.objects_down.is_some_and(|n| n > 0));
        assert!(reading.version.is_some());
    }
    assert!(rest.plain_text && !live.plain_text);
    assert_eq!(rest.objects, live.objects);
    let names = |r: &MonitorReading| -> Vec<_> {
        r.problems
            .iter()
            .map(|p| (p.object.clone(), p.check.clone(), p.severity, p.handled))
            .collect()
    };
    assert_eq!(names(&rest), names(&live));

    std::env::set_var("NERO_SENTINEL_SECRET_TEST_WRONG", "wrong");
    let refused = read(format!("http://{web}/cmk"), "TEST_WRONG").await;
    assert_eq!(refused.state, TargetState::Offline);
    assert!(refused.error.is_some_and(|e| e.contains("refused")));

    // The certificate belongs to another site.
    let other = read(format!("livestatus://{livestatus}/other"), "TEST_CMK").await;
    assert_eq!(other.state, TargetState::Offline);
    assert!(other.error.is_some_and(|e| e.contains("certificate")));
}
