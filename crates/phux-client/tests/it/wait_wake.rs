//! A text wait wakes on pane output, not on its next poll.

use std::time::Duration;

use phux_client::send_keys::send_to;
use phux_client::snapshot::get_screen_scrollback;
use phux_client::wait::{Condition, WaitOutcome, poll_until};
use phux_protocol::ResourceId;
use phux_server::ServerRuntime;
use tokio::sync::oneshot;
use tokio::time::{Instant, sleep, timeout};

use crate::support::{STEP_DEADLINE, seeded_config};

const TERMINAL: ResourceId = ResourceId::local(1);
/// A poll gap no passing run can be explained by.
const FALLBACK_POLL: Duration = Duration::from_secs(30);
/// Loose enough for a loaded CI machine; polling alone cannot get here.
const WAKE_BOUND: Duration = Duration::from_secs(5);

#[test]
fn a_text_wait_wakes_on_output_not_its_poll_gap() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("current-thread runtime");
    tokio::task::LocalSet::new().block_on(&runtime, async {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket = dir.path().join("server.sock");
        let config = seeded_config(socket.clone(), "wait-wake");
        let (shutdown, stopped) = oneshot::channel::<()>();
        let server = tokio::task::spawn_local(async move {
            ServerRuntime::new(config, std::sync::Arc::new(phux_terminal::TerminalEngine))
                .run_async(async move {
                    let _ = stopped.await;
                })
                .await
        });
        let deadline = Instant::now() + STEP_DEADLINE;
        while get_screen_scrollback(&socket, TERMINAL, None, false)
            .await
            .is_err()
        {
            assert!(Instant::now() < deadline, "server never answered");
            sleep(Duration::from_millis(10)).await;
        }

        // The first read misses, then the loop sleeps a gap far longer than
        // the bound: only the output event can end the wait in time.
        let needle = Condition::Contains("WAKE_MARK".to_owned());
        let wait = poll_until(
            &socket,
            TERMINAL,
            &needle,
            Some(FALLBACK_POLL * 2),
            FALLBACK_POLL,
        );
        let output = async {
            sleep(Duration::from_millis(300)).await;
            // The echoed command line does not contain the needle; output does.
            let keys = ["printf 'WAKE_%s\\n' MARK".to_owned(), "Enter".to_owned()];
            send_to(&socket, TERMINAL, &keys).await.expect("send keys");
            Instant::now()
        };
        let (result, sent) = tokio::join!(timeout(FALLBACK_POLL, wait), output);
        let result = result.expect("the wait must end").expect("wait");
        assert_eq!(result.outcome, WaitOutcome::Met);
        let woke_after = sent.elapsed();
        assert!(
            woke_after < WAKE_BOUND,
            "the wait woke {woke_after:?} after the output was sent"
        );

        let _ = shutdown.send(());
        timeout(STEP_DEADLINE, server)
            .await
            .expect("server stopped")
            .expect("server task")
            .expect("server stopped cleanly");
    });
}
