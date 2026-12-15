//! A block known only from the screen reaches an absent phone: a real
//! server, a fake `claude` painting a real permission dialog into a real PTY,
//! a phone that wrote its push grant and left, and a loopback gateway. No
//! `asked` event is ever raised here, so before the blocked notice existed
//! nothing was sent.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{FrameKind, Scope};
use phux_server::LaunchCommand;
use serde_json::Value;
use tempfile::TempDir;

use phux_server_testkit::{SpawnedServer, attach_focused, recv_until, run_local, send_frame};

/// The pane can be slow to get scheduled on a loaded box (see `agent_detect`).
const PUSH_DEADLINE: Duration = Duration::from_secs(60);

/// A fake `claude` that waits for `go`, then paints the permission dialog
/// the `claude` rules match, then idles.
pub(crate) fn write_gated_agent(dir: &Path) -> std::path::PathBuf {
    let gate = format!(
        "while [ ! -f '{}' ]; do sleep 0.1; done",
        dir.join("go").display()
    );
    crate::fake_agent::write_dialog_agent(dir, &gate, "sleep 60")
}

/// A loopback gateway: every JSON body posted to it, answered 202.
pub(crate) fn gateway() -> (String, mpsc::Receiver<Value>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://127.0.0.1:{}/v1/push",
        listener.local_addr().unwrap().port()
    );
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let Ok(mut conn) = conn else { return };
            let mut buf = vec![0u8; 8192];
            let n = conn.read(&mut buf).unwrap_or(0);
            let text = String::from_utf8_lossy(&buf[..n]).into_owned();
            if let Some(body) = text.split("\r\n\r\n").nth(1)
                && let Ok(json) = serde_json::from_str(body)
            {
                let _ = tx.send(json);
            }
            let _ = conn.write_all(b"HTTP/1.1 202 Accepted\r\nConnection: close\r\n\r\n");
        }
    });
    (url, rx)
}

/// A server seeding `demo` with [`write_gated_agent`], after a phone attached,
/// wrote its `key` grant for `url` (read back as the barrier), and left.
/// Returns the server and the seeded pane.
pub(crate) async fn absent_phone(url: &str, key: &str) -> (SpawnedServer, ResourceId) {
    let tmp = TempDir::new().unwrap();
    let agent = write_gated_agent(tmp.path());
    let server = SpawnedServer::seeded_in(tmp, "demo", LaunchCommand::new(agent));
    let mut phone = server.connect().await;
    let terminal = attach_focused(&mut phone, "demo").await;
    let grant = format!(r#"{{"gateway":"{url}","grant":"0123456789abcdef","host":"fr"}}"#);
    let set = phux_server_testkit::set_metadata(1, Scope::Global, key, grant.into_bytes());
    send_frame(&mut phone, &set).await;
    let get = phux_server_testkit::get_metadata(2, Scope::Global, key);
    send_frame(&mut phone, &get).await;
    let stored = recv_until(&mut phone, |_, frame| match frame {
        FrameKind::MetadataValue {
            request_id: 2,
            value,
        } => Some(value),
        _ => None,
    })
    .await;
    assert!(stored.is_some(), "the server refused the grant");
    (server, terminal)
}

#[test]
fn a_screen_detected_block_pushes_an_absent_phone() {
    let _env = crate::agent_detect::shorten_detector_timers();
    let (url, posted) = gateway();
    run_local(async move {
        let (server, terminal) = absent_phone(&url, "phux.push/v1/phone").await;
        tokio::time::sleep(Duration::from_millis(300)).await;

        // The agent asks for permission on screen only.
        std::fs::write(server.tmp.path().join("go"), b"go").unwrap();
        let body = tokio::task::spawn_blocking(move || posted.recv_timeout(PUSH_DEADLINE))
            .await
            .unwrap()
            .expect("the absent phone was never pushed for the block");
        let ResourceId::Local { id } = terminal else {
            panic!("the seeded pane is local");
        };
        assert_eq!(body["action"], "open", "{body}");
        assert_eq!(body["question"], "blocked", "{body}");
        assert_eq!(body["host"], "fr", "{body}");
        assert_eq!(body["pane"], format!("local:{id}"), "{body}");
    });
}
