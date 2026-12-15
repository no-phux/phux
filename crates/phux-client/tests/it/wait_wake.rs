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
/// Gap between sends of the output, until the wait ends.
const RESEND: Duration = Duration::from_millis(300);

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

        // The first read misses, then the loop sleeps a gap longer than this
        // test may run: only an output event can end the wait.
        let needle = Condition::Contains("WAKE_MARK".to_owned());
        let wait = poll_until(
            &socket,
            TERMINAL,
            &needle,
            Some(FALLBACK_POLL * 2),
            FALLBACK_POLL,
        );
        // The wait subscribes to output on its own connection, and output
        // sent before that subscription is live raises no event for it. On a
        // loaded machine that can take longer than any fixed delay, so keep
        // sending until the wait ends rather than sending once.
        let output = async {
            // The echoed command line does not contain the needle; output does.
            let keys = ["printf 'WAKE_%s\\n' MARK".to_owned(), "Enter".to_owned()];
            loop {
                sleep(RESEND).await;
                send_to(&socket, TERMINAL, &keys).await.expect("send keys");
            }
        };
        let result = tokio::select! {
            result = timeout(FALLBACK_POLL, wait) => result,
            () = output => unreachable!("the sender never stops"),
        };
        let result = result
            .expect("the wait must end before its poll gap")
            .expect("wait");
        assert_eq!(result.outcome, WaitOutcome::Met);

        let _ = shutdown.send(());
        timeout(STEP_DEADLINE, server)
            .await
            .expect("server stopped")
            .expect("server task")
            .expect("server stopped cleanly");
    });
}
