use super::*;

type Tried = Result<(), Box<dyn std::error::Error>>;

/// A key after a reflow: its reply brings the new picture, without the wait
/// for the end of a drag, and only one.
#[tokio::test(start_paused = true)]
async fn the_echo_of_a_key_settles_a_size_at_once() -> Tried {
    on_local!(async {
        let bundle = TerminalActor::new_with_command(CommandBuilder::new("/bin/cat"), 80, 24)?;
        let handle = bundle.handle;
        let mut out = handle.output.subscribe();
        let pty = bundle.actor.process.pty.as_ref().ok_or("no PTY")?;
        let master = std::sync::Arc::clone(&pty.master);
        let join = tokio::task::spawn_local(bundle.actor.run());
        let request = ResizeRequest {
            cell_px: Some((9, 18)),
            ..grid_resize(79, 24)
        };
        resize(&handle, request);
        wait_for_winsize(&master, (79, 24, 711, 432)).await;
        let start = tokio::time::Instant::now();
        handle
            .terminal()?
            .ordered_input
            .submit(EncodedInputRequest::legacy_probe(b"x".to_vec(), true))?;

        // Keep paused time from auto-advancing while the real PTY responds.
        let deadline = std::time::Instant::now() + ACTOR_EXIT_DEADLINE;
        while !matches!(out.try_recv(), Ok(ResourceOutput::Live { .. })) {
            assert!(std::time::Instant::now() < deadline, "no PTY echo");
            tokio::task::yield_now().await;
        }
        assert_eq!(told(&mut out), 1);
        assert!(start.elapsed() < RESIZE_SETTLES);
        settle().await;
        assert_eq!(told(&mut out), 0);
        stop(&bundle.token, join).await;
        Ok(())
    })
    .await
}

/// New cells in the same grid: the program's window and the mouse have them,
/// and nobody draws anew, for no text has moved.
#[tokio::test(flavor = "current_thread")]
async fn new_cells_in_the_same_grid_tell_only_the_program() -> Tried {
    on_local!(async {
        let bundle = TerminalActor::new_with_command(CommandBuilder::new("/bin/cat"), 80, 24)?;
        let pty = bundle.actor.process.pty.as_ref().ok_or("no PTY")?;
        let master = std::sync::Arc::clone(&pty.master);
        let handle = bundle.handle.clone();
        let mut out = handle.output.subscribe();
        let input = bundle.actor.process.input_snapshot_tx.subscribe();
        let join = tokio::task::spawn_local(bundle.actor.run());

        let request = ResizeRequest {
            cell_px: Some((9, 18)),
            ..grid_resize(80, 24)
        };
        resize(&handle, request);
        wait_for_winsize(&master, (80, 24, 720, 432)).await;
        assert_eq!(input.borrow().cell_px, (9, 18), "the mouse needs them");
        tokio::time::sleep(RESIZE_SETTLES * 4).await;
        assert_eq!(told(&mut out), 0);

        resize(&handle, grid_resize(40, 10));
        let resized = tokio::time::timeout(ACTOR_EXIT_DEADLINE, out.recv()).await??;
        assert!(matches!(resized, ResourceOutput::Resized));
        stop(&bundle.token, join).await;
        Ok(())
    })
    .await
}

/// The size that a pane has already, also after one that never got here.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn nobody_draws_anew_for_the_same_size() -> Tried {
    on_local!(async {
        let bundle = TerminalActor::new_with_seed(80, 24, b"marker")?;
        let handle = bundle.handle.clone();
        let mut out = handle.output.subscribe();
        let join = tokio::task::spawn_local(bundle.actor.run());
        resize(&handle, grid_resize(100, 40));
        resize(&handle, grid_resize(80, 24));
        settle().await;
        assert_eq!(told(&mut out), 0);
        resize(&handle, grid_resize(40, 10));
        settle().await;
        assert_eq!(told(&mut out), 1);
        assert_eq!(grid(&handle).await?, (40, 10));
        stop(&bundle.token, join).await;
        Ok(())
    })
    .await
}

/// Someone drags the edge of a window: every step begins the wait anew.
#[tokio::test(start_paused = true)]
async fn a_drag_is_told_once_and_at_its_end() -> Tried {
    on_local!(async {
        let bundle = TerminalActor::new_with_seed(80, 24, b"drag")?;
        let handle = bundle.handle.clone();
        let mut out = handle.output.subscribe();
        let join = tokio::task::spawn_local(bundle.actor.run());
        for cols in [70, 60, 50, 60, 70, 80, 90, 100] {
            resize(&handle, grid_resize(cols, 24));
            tokio::time::sleep(RESIZE_SETTLES / 2).await;
            assert_eq!(told(&mut out), 0, "at {cols}");
        }
        tokio::time::sleep(RESIZE_SETTLES * 4).await;
        assert_eq!(told(&mut out), 1);
        assert_eq!(grid(&handle).await?, (100, 24));
        stop(&bundle.token, join).await;
        Ok(())
    })
    .await
}

/// Zeros, 1x1, extreme shapes and a spike that shrinks on both sides.
#[tokio::test(start_paused = true)]
async fn no_size_stops_the_actor() -> Tried {
    on_local!(async {
        let bundle = TerminalActor::new_with_seed(80, 24, b"crash-hunt")?;
        let handle = bundle.handle.clone();
        let join = tokio::task::spawn_local(bundle.actor.run());
        for (cols, rows) in [
            (0, 0),
            (1, 1),
            (1, 200),
            (200, 1),
            (0, 0),
            (300, 300),
            (1, 1),
            (3, 3),
            (2, 2),
            (1, 1),
            (5, 1),
            (1, 5),
            (100, 30),
        ] {
            resize(&handle, grid_resize(cols, rows));
            // Each is applied, for the mailbox keeps only the newest.
            assert_eq!(grid(&handle).await?, (cols.max(1), rows.max(1)));
        }
        stop(&bundle.token, join).await;
        Ok(())
    })
    .await
}

/// A size that still waits as the program ends: the last picture has it.
#[tokio::test(flavor = "current_thread")]
async fn a_size_that_waits_is_told_before_the_exit() -> Tried {
    let mut command = CommandBuilder::new("/bin/sh");
    command.args(["-c", "exit 0"]);
    let mut bundle = TerminalActor::new_with_command(command, 80, 24)?;
    let mut out = bundle.handle.output.subscribe();
    let mut exit = bundle.exit_notify.take().ok_or("no exit")?;
    let actor = &mut bundle.actor;
    tokio::time::timeout(ACTOR_EXIT_DEADLINE, async {
        while actor.process.exit.is_none() {
            let output = actor.process.pty_rx.as_mut().ok_or("no output")?;
            let event = output.recv().await;
            let _ = actor.service_pty_event(event).await;
        }
        Ok::<(), &str>(())
    })
    .await??;
    resize(&bundle.handle, grid_resize(40, 10));
    assert_eq!(told(&mut out), 0);
    assert!(exit.try_recv().is_err());

    actor.notify_exit().await;
    assert_eq!(told(&mut out), 1);
    let terminal = actor.terminal.borrow();
    let terminal = terminal.try_terminal().ok_or("no terminal")?;
    assert_eq!((terminal.cols()?, terminal.rows()?), (40, 10));
    assert_eq!(exit.try_recv()?.status, Some(0));
    Ok(())
}
