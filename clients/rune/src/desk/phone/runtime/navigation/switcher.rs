use super::*;
use phux_protocol::wire::frame::Command;

mod cache;

/// The screen reads the switcher sent since the last look, by pane; any
/// attach or input fails.
fn reads(client: &Client) -> Vec<(u32, u32)> {
    let mut reads = Vec::new();
    for frame in client.take_outbound() {
        match FrameKind::decode(&frame).unwrap().0 {
            FrameKind::Command {
                request_id,
                command:
                    Command::GetScreen {
                        terminal_id,
                        request_scrollback: None,
                        cells,
                        format: 0,
                    },
            } => {
                assert!(cells, "a preview reads the cells' colours");
                reads.push((terminal_id.local_id().unwrap(), request_id));
            }
            FrameKind::Attach { .. }
            | FrameKind::InputKey { .. }
            | FrameKind::InputPaste { .. } => panic!("preview changed the live session"),
            _ => {}
        }
    }
    reads
}

fn read_request(client: &Client, pane: u32) -> u32 {
    match reads(client)[..] {
        [(read, id)] if read == pane => id,
        ref other => panic!("one read-only screen request of {pane}, not {other:?}"),
    }
}

/// The server answers read `id` with `rows`, as `poll` hands it over.
fn answer_read(rt: &mut Runtime<Desk>, client: &Client, id: u32, rows: &[&str]) -> bool {
    let json = serde_json::json!({ "cols": 80, "rows": 24, "lines": rows }).to_string();
    let mut applied = false;
    rt.update(|d, tx| {
        applied = d.apply(
            client,
            phux_client_runtime::control::Event::CommandResult {
                request_id: id,
                result: CommandResult::OkWith(CommandValue::Json(json)),
            },
            tx,
        );
    });
    applied
}

/// Swiping previews without attaching. The session on screen needs no
/// read (its live grid is the preview); another's read is kept for it.
#[test]
fn switcher_preview_visual_review_frames() {
    let (client, mut rt) = detailed();
    rt.set_viewport((393.0, 852.0), 2.0);
    rt.set_system_reduced_motion(true);
    settle_ticks(&mut rt);
    let _ = client.take_outbound();
    tap(&mut rt, "phone-place", 0.1);
    assert_eq!(rt.state.phone_page(), Some(Page::Switcher));
    let before = heading(&rt);
    assert!(rt.state.shown_frame().is_some());
    assert_eq!(reads(&client), [], "the live grid is the preview");
    let (x, y) = rt.find("phone-switcher-card").unwrap();
    // Past a third of the stage, as the terminal's swipe pages.
    for (phase, dx, at) in [
        (TouchPhase::Started, 0.0, 0.3),
        (TouchPhase::Moved, -100.0, 0.38),
        (TouchPhase::Ended, -150.0, 0.44),
    ] {
        rt.touch(1, phase, x + dx, y, at);
        settle_ticks(&mut rt);
    }
    assert_eq!(
        rt.state.phone_page(),
        Some(Page::Switcher),
        "swiping doesn't open the card"
    );
    assert_eq!(heading(&rt), before);
    let second = read_request(&client, 4);
    assert!(!answer_read(&mut rt, &client, second + 100, &["not ours"]));
    let rows = ["", "Pinned to the previewed session", "  ❯ ", ""];
    assert!(answer_read(&mut rt, &client, second, &rows));
    settle_ticks(&mut rt);
    let (session, ..) = rt.state.switcher_selection().unwrap();
    let preview = rt.state.cached_session_preview(session).expect("kept");
    assert_eq!(preview.frame.row_text(1), "Pinned to the previewed session");
    assert_eq!(preview.anchor, 2, "anchored on its last words");
    if crate::test_support::snap::dir("composer").is_some() {
        run_frames(&mut rt, 90);
        let size = (786, 1704);
        let pixels = crate::ui::offscreen_as_app(crate::test_support::gpu(), &mut rt, size);
        let scenario = "session preview";
        crate::test_support::snap::frame("composer", "switcher-393", &rt, size, &pixels, scenario);
    }
    tap(&mut rt, "phone-switcher-card", 0.7);
    // Its terminal is still on its way: the switcher waits a moment for
    // it, as a Sessions pick does, then goes onto its stand-in.
    rt.update(crate::desk::Desk::pass_pick_hold);
    assert!(rt.state.phone_page().is_none());
    assert_ne!(heading(&rt), before);
    no_terminal_input(&client);
}

fn switcher_page(rt: &Runtime<Desk>) -> &crate::desk::phone::switcher::Switcher {
    rt.state.phone.as_ref().unwrap().switcher.as_ref().unwrap()
}

fn card_shift(rt: &Runtime<Desk>) -> [f32; 2] {
    switcher_page(rt).slide.shift.get()
}

fn previewed(rt: &Runtime<Desk>) -> usize {
    rt.state.switcher_selection().unwrap().1
}

fn feedback(rt: &mut Runtime<Desk>) -> Option<crate::desk::phone::haptics::Feedback> {
    crate::desk::phone::haptics::Feedback::taken(rt)
}

/// The switcher's card is swiped as the terminal is: one to one with the
/// finger and without a view running per move, a rubber band where no
/// session lies beyond, home again when let go short, a detent once at a
/// third of the stage, and a page there or on a flick.
#[test]
fn the_switcher_card_follows_the_finger_and_pages_as_the_terminal_does() {
    use crate::desk::phone::haptics::Feedback;
    use TouchPhase::{Ended, Moved, Started};
    let (client, mut rt) = detailed();
    rt.set_system_reduced_motion(true);
    settle_ticks(&mut rt);
    // The app's poll: where a paged card settles.
    rt.poll = Some(Desk::poll);
    tap(&mut rt, "phone-place", 0.1);
    let (x, y) = rt.find("phone-switcher-card").unwrap();
    let _ = feedback(&mut rt);
    // One to one, with no commit per move.
    rt.touch(1, Started, x, y, 1.0);
    rt.touch(1, Moved, x - 20.0, y, 1.01);
    settle_ticks(&mut rt);
    let commits = rt.stats.commits;
    for dx in [40.0, 80.0, 120.0] {
        rt.touch(1, Moved, x - dx, y, 1.02);
        rt.frame(1.0 / 60.0);
        assert_eq!(card_shift(&rt), [-dx, 0.0]);
    }
    assert_eq!(rt.stats.commits, commits, "a move ran the view");
    assert_eq!(feedback(&mut rt), None, "short of a third");
    // Past a third of the stage: one detent.
    rt.touch(1, Moved, x - 140.0, y, 1.03);
    rt.frame(1.0 / 60.0);
    assert_eq!(feedback(&mut rt), Some(Feedback::Detent));
    rt.touch(1, Moved, x - 150.0, y, 1.04);
    rt.frame(1.0 / 60.0);
    assert_eq!(feedback(&mut rt), None, "once per crossing");
    // Back short of it and let go, still: home, on the same session.
    rt.touch(1, Moved, x - 60.0, y, 1.05);
    run_frames(&mut rt, 12);
    rt.touch(1, Ended, x - 60.0, y, 1.3);
    settle_ticks(&mut rt);
    assert_eq!(previewed(&rt), 0);
    assert_eq!(card_shift(&rt), [0.0, 0.0]);
    // Before the first session nothing lies beyond: it resists.
    rt.touch(1, Started, x, y, 2.0);
    rt.touch(1, Moved, x + 20.0, y, 2.01);
    rt.touch(1, Moved, x + 200.0, y, 2.02);
    rt.frame(1.0 / 60.0);
    let band = card_shift(&rt)[0];
    assert!(band > 0.0 && band < 100.0, "rubber band: {band}");
    rt.touch(1, Ended, x + 200.0, y, 2.03);
    settle_ticks(&mut rt);
    assert_eq!(previewed(&rt), 0);
    // A flick pages, ticking the detent it never crossed.
    let _ = feedback(&mut rt);
    rt.touch(1, Started, x, y, 3.0);
    rt.touch(1, Moved, x - 20.0, y, 3.01);
    rt.frame(1.0 / 60.0);
    rt.touch(1, Moved, x - 60.0, y, 3.02);
    rt.touch(1, Ended, x - 60.0, y, 3.03);
    settle_ticks(&mut rt);
    assert_eq!(previewed(&rt), 1, "a flick pages");
    assert_eq!(feedback(&mut rt), Some(Feedback::Detent));
    assert_eq!(rt.state.phone_page(), Some(Page::Switcher));
    // The next card was drawn beside the stage and settles in, next frame.
    run_frames(&mut rt, 30);
    assert_eq!(card_shift(&rt), [0.0, 0.0]);
    no_terminal_input(&client);
}

/// The session a swipe went to: the one on its way to the screen, else the
/// one on it. The bars keep naming the session on screen until its grid
/// lands.
fn heading(rt: &Runtime<Desk>) -> Option<String> {
    let desk = &rt.state;
    let pending = desk.pending_switch().and_then(|(session, _)| {
        let topology = desk.connection.topology.as_ref()?;
        Some(topology.session(session)?.name.clone())
    });
    pending.or_else(|| desk.selected_session_name())
}
