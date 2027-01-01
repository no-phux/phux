//! What the program wrote for the old size is laid out at the old size, also
//! when it still waits in the actor's queue as the new size comes.

use super::*;

type Failed = Box<dyn std::error::Error>;

/// What a line editor prints that reaches the last of 80 columns: the space
/// and the return bring the cursor to the next row there, and in the middle
/// of what is already there at any other width.
const EDITS: &str =
    r#"printf '%080d \r%044d' 0 0 | tr 0 x; read -r line; printf '\r\nran %s\r\n' "$line""#;
const WRAPPED: usize = 80 + 44;

fn rows(actor: &TerminalActor) -> Result<Vec<String>, Failed> {
    let terminal = actor.terminal.borrow();
    Ok(render_viewport(
        terminal.try_terminal().ok_or("a terminal")?,
    ))
}

/// The next output of the program, straight from the reader.
async fn read(output: &mut mpsc::Receiver<PtyEvent>) -> Result<Bytes, Failed> {
    match tokio::time::timeout(ACTOR_EXIT_DEADLINE, output.recv()).await? {
        Some(PtyEvent::Bytes { chunk, .. }) => Ok(chunk),
        _ => Err("the program ended".into()),
    }
}

fn wrote(chunk: impl Into<Bytes>) -> PtyEvent {
    PtyEvent::Bytes {
        chunk: chunk.into(),
        read_at: std::time::Instant::now(),
    }
}

#[tokio::test(flavor = "current_thread")]
async fn output_that_waits_is_laid_out_at_the_size_it_was_written_for() -> Result<(), Failed> {
    let mut cmd = CommandBuilder::new("/bin/sh");
    cmd.args(["-c", EDITS]);
    let TerminalActorBundle {
        mut actor, handle, ..
    } = TerminalActor::new_with_command(cmd, 80, 24)?;
    let mut live = handle.output.subscribe();

    // Everything the program wrote so far waits for the actor.
    let mut program = actor.process.pty_rx.take().ok_or("a reader")?;
    let (queue, waits) = mpsc::channel(128);
    actor.process.pty_rx = Some(waits);
    let mut shown = 0;
    while shown < WRAPPED {
        let chunk = read(&mut program).await?;
        shown += chunk.split(|byte| *byte == b'x').count() - 1;
        queue.try_send(wrote(chunk))?;
    }

    actor.service_resize_request(grid_resize(52, 24));
    // The loop's next turns.
    while let Some(Ok(event)) = actor.process.pty_rx.as_mut().map(mpsc::Receiver::try_recv) {
        assert!(actor.service_pty_event_now(event));
    }

    let x = |many| "x".repeat(many);
    assert_eq!(&rows(&actor)?[..3], [x(52), x(52), x(20)]);
    // Who follows the output from the same start has the same cells.
    let mut follower = GhosttyTerminal::new(80, 24)?;
    while let Ok(ResourceOutput::Live { bytes, .. }) = live.try_recv() {
        follower.vt_write(&bytes);
    }
    follower.resize(52, 24, 8, 16)?;
    assert_eq!(render_viewport(&follower), rows(&actor)?);

    // The program reads what is typed next, whole.
    actor.service_encoded_input_batch(EncodedInputRequest::legacy(b"typed\n".to_vec()));
    while !rows(&actor)?.iter().any(|row| row == "ran typed") {
        let chunk = read(&mut program).await?;
        assert!(actor.service_pty_event_now(wrote(chunk)));
    }
    actor.process.shutdown_pty().await;
    Ok(())
}

/// A flood does not hold up a size: one bounded burst goes first.
#[test]
fn a_flood_does_not_hold_up_a_size() -> Result<(), Failed> {
    const CHUNK: usize = 4 * 1024;
    let mut actor = TerminalActor::new(80, 24)?.actor;
    let (queue, _input) = actor.install_test_pty_channels();
    while queue.try_send(wrote(vec![b'x'; CHUNK])).is_ok() {}
    let waiting = queue.max_capacity();

    actor.service_resize_request(grid_resize(52, 24));

    assert_eq!((actor.cols, actor.rows), (52, 24));
    assert_eq!(queue.capacity(), MAX_PTY_COALESCE_BYTES / CHUNK);
    assert!(queue.capacity() < waiting);
    // The same size again lays nothing out, so nothing goes ahead of it.
    let left = queue.capacity();
    actor.service_resize_request(grid_resize(52, 24));
    assert_eq!(queue.capacity(), left);
    Ok(())
}

/// The end of the program can wait behind its last words.
#[tokio::test(flavor = "current_thread")]
async fn the_end_that_waits_is_not_lost() -> Result<(), Failed> {
    for last in [Some("bye"), None] {
        let mut actor = TerminalActor::new(80, 24)?.actor;
        let (queue, _input) = actor.install_test_pty_channels();
        if let Some(last) = last {
            queue.try_send(wrote(last))?;
        }
        queue.try_send(PtyEvent::Eof)?;

        actor.service_resize_request(grid_resize(52, 24));

        assert_eq!(rows(&actor)?[0], last.unwrap_or_default());
        let output = actor.process.pty_rx.as_mut().ok_or("still read")?;
        let end = tokio::time::timeout(ACTOR_EXIT_DEADLINE, output.recv()).await?;
        assert!(matches!(end, None | Some(PtyEvent::Eof)));
    }
    Ok(())
}
