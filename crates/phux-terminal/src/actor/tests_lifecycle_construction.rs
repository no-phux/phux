use super::*;
#[test]
fn seeded_default_colors_are_installed_before_actor_run() {
    use phux_protocol::caps::{TerminalColor, TerminalDefaultColors};

    let colors = TerminalDefaultColors {
        foreground: TerminalColor {
            r: 208,
            g: 208,
            b: 208,
        },
        background: TerminalColor {
            r: 18,
            g: 24,
            b: 27,
        },
    };
    let bundle = TerminalActor::build_with_token_and_colors(
        80,
        24,
        None,
        test_scrollback(100),
        CancellationToken::new(),
        Some(colors),
    )
    .expect("actor");
    let mut actor = bundle.actor;
    {
        let canonical = actor.terminal.borrow();
        let terminal = canonical.try_terminal().expect("no capture in flight");
        assert_eq!(
            terminal.default_fg_color().expect("foreground"),
            Some(libghostty_vt::color::Rgb {
                r: 208,
                g: 208,
                b: 208,
            })
        );
        assert_eq!(
            terminal.default_bg_color().expect("background"),
            Some(libghostty_vt::color::Rgb {
                r: 18,
                g: 24,
                b: 27,
            })
        );
    }

    let (_pty_output, mut pty_input) = actor.install_test_pty_channels();
    let first = b"\x1b]10;?\x1b";
    let second = b"\\\x1b]11;?\x1b\\";
    actor.terminal.borrow_mut().vt_write(first);
    actor.terminal.borrow_mut().vt_write(second);
    assert_eq!(
        pty_input.try_recv().expect("OSC 10 reply").bytes.as_ref(),
        b"\x1b]10;rgb:d0d0/d0d0/d0d0\x1b\\"
    );
    assert_eq!(
        pty_input.try_recv().expect("OSC 11 reply").bytes.as_ref(),
        b"\x1b]11;rgb:1212/1818/1b1b\x1b\\"
    );
    assert!(pty_input.try_recv().is_err(), "each query is answered once");
}

#[test]
fn ask_marker_parse() {
    for title in ["", "vim README.md", "phux-ask", "phux-ask[q1]"] {
        assert_eq!(AskMarker::parse(title), None, "{title:?}");
    }
    let cases: &[(&str, &str, &str, &[&str])] = &[
        ("phux-ask:Proceed?", "", "Proceed?", &[]),
        (
            "phux-ask[q1]:Deploy to prod??s=Yes|No|Hold",
            "q1",
            "Deploy to prod?",
            &["Yes", "No", "Hold"],
        ),
        ("phux-ask:Ready??s=", "", "Ready?", &[]),
        ("phux-ask:Pick??s=a||b", "", "Pick?", &["a", "b"]),
    ];
    for (title, id, question, suggestions) in cases {
        let marker = AskMarker::parse(title).expect("a phux-ask marker");
        assert_eq!(marker.id, *id, "{title}");
        assert_eq!(marker.question, *question, "{title}");
        assert_eq!(marker.suggestions, *suggestions, "{title}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn snapshot_is_not_starved_by_a_refilling_pty_producer() {
    tokio::task::LocalSet::new()
        .run_until(snapshot_under_pty_pressure(1024))
        .await;
}

/// A PTY-less actor's upgrade handle has a snapshot but no descriptors.
#[tokio::test(flavor = "current_thread")]
async fn upgrade_handle_no_pty_has_snapshot_but_no_descriptors() {
    on_local!(async {
        let bundle = TerminalActor::new_with_seed(20, 5, b"seeded").expect("new_with_seed");
        let handle = bundle.handle.clone();
        let _token = bundle.token;
        tokio::task::spawn_local(bundle.actor.run());

        let h = request_upgrade(&handle, phux_terminal_api::handoff::Wants::Picture).await;
        assert!(h.master_fd.is_none());
        assert_eq!(h.child_pid, None);
        assert_eq!((h.cols, h.rows), (20, 5));
        assert!(
            String::from_utf8_lossy(&h.vt_replay_bytes).contains("seeded"),
            "replay snapshot should carry the seeded text"
        );
    })
    .await;
}

/// A PTY-backed actor's upgrade handle carries the master fd and child pid.
#[tokio::test(flavor = "current_thread")]
async fn upgrade_handle_with_pty_exposes_fd_and_pid() {
    on_local!(async {
        let mut cmd = portable_pty::CommandBuilder::new("sleep");
        cmd.arg("30");
        let bundle = TerminalActor::new_with_command(cmd, 80, 24).expect("new_with_command");
        let handle = bundle.handle.clone();
        let token = bundle.token.clone();
        tokio::task::spawn_local(bundle.actor.run());

        let h = request_upgrade(&handle, phux_terminal_api::handoff::Wants::Picture).await;
        assert!(h.master_fd.is_some(), "PTY actor should expose a master fd");
        assert!(h.child_pid.is_some(), "PTY actor should expose a child pid");

        // Cancel so the actor reaps the `sleep` child.
        token.cancel();
    })
    .await;
}

/// A family, a keycap, a heart and a flag are one character each, as in Ghostty.
#[test]
fn characters_of_several_code_points_take_the_cells_of_one()
-> Result<(), Box<dyn std::error::Error>> {
    let mut actor = TerminalActor::build_with_token_and_colors(
        80,
        24,
        None,
        test_scrollback(100),
        CancellationToken::new(),
        None,
    )?
    .actor;
    let (_pty_output, mut pty_input) = actor.install_test_pty_channels();
    // A reset goes back to what a new pane has.
    for reset in ["", "\x1b[?2027l\x1bc"] {
        for text in [
            "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}\u{200d}\u{1f466}",
            "1\u{fe0f}\u{20e3}",
            "\u{2764}\u{fe0f}",
            "\u{1f1f3}\u{1f1f1}",
        ] {
            let mut canonical = actor.terminal.borrow_mut();
            canonical.vt_write(format!("{reset}\x1b[2J\x1b[H{text}\x1b[?2027$p").as_bytes());
            let terminal = canonical.try_terminal().ok_or("a capture is in flight")?;
            assert_eq!(terminal.cursor_x()?, 2, "{text}");
            let screen = crate::grid::SnapshotSynthesizer::new()?.screen_state(terminal, 0)?;
            assert_eq!(screen.lines[0], text);
            assert_eq!(pty_input.try_recv()?.bytes.as_ref(), b"\x1b[?2027;1$y");
        }
    }
    Ok(())
}
