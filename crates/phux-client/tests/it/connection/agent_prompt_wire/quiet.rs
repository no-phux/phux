//! `--when-quiet`: a send held while someone types into the pane.

use super::*;
use phux_client::agent_prompt::PromptQuiet;
use phux_client::send_keys::{QuietSend, paste_submit, paste_when_quiet, send_when_quiet};
use phux_protocol::input::paste::PasteTrust;

const QUIET: PromptQuiet = PromptQuiet {
    quiet: Duration::from_secs(2),
    timeout: Duration::from_millis(500),
};

async fn quiet_prompt(socket: &Path, fill: u8) -> Result<PromptOutcome, PromptError> {
    prompt_agent(
        socket,
        &ResourceId::local(7),
        "ship it",
        op_id(fill),
        &always_ok,
        None,
        Some(&QUIET),
    )
    .await
}

/// Someone types and then stops: the prompt is resent under the same id
/// until the server writes it.
#[tokio::test]
async fn a_quiet_prompt_lands_once_typing_stops() {
    let script = Script::new(Some(record("idle"))).quiet().apply(vec![
        refused(ErrorCode::PreconditionFailed),
        refused(ErrorCode::PreconditionFailed),
        CommandResult::Ok,
    ]);
    let (_server, socket, seen) = serve(script);
    let outcome = quiet_prompt(&socket, 0x51).await.expect("typing stopped");
    assert_eq!(outcome.delivery, Delivery::Acked);
    let ids = seen.lock().expect("ids").clone();
    assert_eq!(ids.len(), 3);
    assert!(ids.iter().all(|id| *id == op_id(0x51)));
}

/// Typing that never stops: the timeout ends it, and every attempt was
/// refused, so nothing was written.
#[tokio::test]
async fn a_quiet_prompt_times_out_while_typing_continues() {
    let script = Script::new(Some(record("idle")))
        .quiet()
        .apply(vec![refused(ErrorCode::PreconditionFailed)]);
    let (_server, socket, seen) = serve(script);
    let err = quiet_prompt(&socket, 0x52).await.expect_err("never quiet");
    assert!(
        matches!(err, PromptError::Refused(Refusal::NotQuiet(_))),
        "{err:?}"
    );
    assert!(seen.lock().expect("ids").len() > 1, "it asked again");

    let sent = send_when_quiet(
        &socket,
        &ResourceId::local(7),
        &["ship it".to_owned(), "Enter".to_owned()],
        QUIET.quiet,
        QUIET.timeout,
    )
    .await
    .expect("refused, not failed");
    assert_eq!(sent, QuietSend::TimedOut);
}

/// `paste --when-quiet` while typing never stops: each ask is the paste as
/// one event, every one refused, so it times out with nothing written.
#[tokio::test]
async fn a_quiet_paste_times_out_while_typing_continues() {
    let trace: WireTrace = Arc::default();
    let script = Script::new(Some(record("idle")))
        .quiet()
        .apply(vec![refused(ErrorCode::PreconditionFailed)])
        .traced(Arc::clone(&trace));
    let (_server, socket, seen) = serve(script);
    let sent = paste_when_quiet(
        &socket,
        &ResourceId::local(7),
        b"line one\nline two".to_vec(),
        PasteTrust::Trusted,
        QUIET.quiet,
        QUIET.timeout,
    )
    .await
    .expect("refused, not failed");
    assert_eq!(sent, QuietSend::TimedOut);
    let applies: Vec<usize> = trace
        .lock()
        .expect("trace")
        .iter()
        .filter_map(|frame| match frame {
            Observed::ApplyInput { events, .. } => Some(events.len()),
            _ => None,
        })
        .collect();
    assert!(applies.len() > 1, "it asked again: {applies:?}");
    assert!(applies.iter().all(|events| *events == 1), "{applies:?}");
    assert_eq!(seen.lock().expect("ids").len(), applies.len());
}

/// A server that would ignore `quiet_ms` and write at once is never sent
/// the batch.
#[tokio::test]
async fn a_quiet_send_refuses_a_server_without_quiet_input() {
    let (_server, socket, seen) = serve(Script::new(Some(record("idle"))));
    let err = quiet_prompt(&socket, 0x53).await.expect_err("old server");
    assert!(
        matches!(err, PromptError::Refused(Refusal::QuietUnsupported)),
        "{err:?}"
    );
    let sent = send_when_quiet(
        &socket,
        &ResourceId::local(7),
        &["ship it".to_owned()],
        QUIET.quiet,
        QUIET.timeout,
    )
    .await
    .expect("refused, not failed");
    assert_eq!(sent, QuietSend::ServerTooOld);
    assert!(
        seen.lock().expect("ids").is_empty(),
        "nothing was submitted"
    );
}

/// `paste --submit` (`phux send --submit`): the text and its Enter ride one
/// `APPLY_INPUT`, the batch `agent prompt` sends, so no other client's input
/// can land between them; one trailing newline is dropped first.
#[tokio::test]
async fn a_submitted_paste_is_one_batch_of_text_then_enter() {
    for (input, expected) in [
        ("ship it\n", "ship it"),
        ("one\r\ntwo\r\n\r\n", "one\r\ntwo\r\n"),
        ("\r\n", ""),
    ] {
        assert_submission(input, expected).await;
    }
}

async fn assert_submission(input: &str, expected: &str) {
    let trace: WireTrace = Arc::default();
    let script = Script::new(None).traced(Arc::clone(&trace));
    let (_server, socket, seen) = serve(script);
    let sent = paste_submit(
        &socket,
        &ResourceId::local(7),
        input.as_bytes().to_vec(),
        PasteTrust::Trusted,
        None,
    )
    .await
    .expect("acknowledged");
    let events = phux_client::agent_prompt::prompt_events(expected);
    assert_eq!(sent, QuietSend::Sent(events.len()));
    let batches: Vec<Vec<InputEvent>> = trace
        .lock()
        .expect("trace")
        .iter()
        .filter_map(|frame| match frame {
            Observed::ApplyInput { events, .. } => Some(events.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(batches, [events], "one input: the paste, then Enter");
    assert_eq!(seen.lock().expect("ids").len(), 1);
}
