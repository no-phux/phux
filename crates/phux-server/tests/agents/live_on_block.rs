//! A closed phone's Lock Screen card hears its agents: a real server, a fake
//! `claude` painting a permission dialog into a real PTY, a phone that wrote
//! its Live Activity grant and left, and a loopback gateway.

use std::time::Duration;

use phux_server_testkit::run_local;

use crate::push_on_block::{absent_phone, gateway};

const LIVE_DEADLINE: Duration = Duration::from_secs(60);

#[test]
fn an_absent_phone_hears_the_counts_when_an_agent_blocks() {
    let _env = crate::agent_detect::shorten_detector_timers();
    let (url, posted) = gateway();
    run_local(async move {
        let (server, _) = absent_phone(&url, "phux.live/v1/phone").await;

        let next = move |posted: std::sync::mpsc::Receiver<serde_json::Value>| async move {
            tokio::task::spawn_blocking(move || {
                let body = posted
                    .recv_timeout(LIVE_DEADLINE)
                    .expect("nothing was posted");
                (body, posted)
            })
            .await
            .unwrap()
        };
        // Leaving syncs the card to what is true now.
        let (body, posted) = next(posted).await;
        assert_eq!(
            (&body["host"], &body["waiting"]),
            (&"fr".into(), &0.into()),
            "{body}"
        );

        std::fs::write(server.tmp.path().join("go"), b"go").unwrap();
        let (mut body, mut posted) = next(posted).await;
        while body["waiting"] == 0 {
            (body, posted) = next(posted).await;
        }
        assert_eq!(body["waiting"], 1, "{body}");
        assert_eq!(body["schema_version"], 1, "{body}");
        let mut fields: Vec<_> = body.as_object().unwrap().keys().cloned().collect();
        fields.sort();
        assert_eq!(
            fields,
            ["host", "schema_version", "waiting", "working"],
            "counts only"
        );
    });
}
