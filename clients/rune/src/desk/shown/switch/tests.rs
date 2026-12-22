//! A switch between sessions against a server that streams another
//! session's pane only once the window asks, and answers late.

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{Command, FrameKind};

use crate::desk::Desk;
use crate::keys::Typed;
use crate::test_support::{self, terminal::Replica};

/// Frames a switch waits for its stream: 0.4 s at 120 Hz.
const LATE: u32 = 48;

fn id(n: u32) -> ResourceId {
    ResourceId::local(n)
}

/// A window on `budget` (terminals 1 and 3) beside `s2` (2 and 4), whose
/// server answers every stream request `after` frames late.
struct World {
    replica: Replica,
    rt: rune::Runtime<Desk>,
    clock: f64,
    after: u32,
    /// Typed input the window sent, by terminal, in order.
    typed: Vec<(ResourceId, String)>,
    /// Terminals the window pasted into.
    pasted: Vec<ResourceId>,
    /// Terminals the window resized.
    resized: Vec<ResourceId>,
}

impl World {
    fn new(after: u32) -> Self {
        let replica = Replica::home_only(80, 24, 4, 2);
        let mut desk = replica.window();
        desk.settings.tab_bar = phux_config_core::rune::TabBar::Hidden;
        desk.show(&id(1), "budget");
        let rt = test_support::app(desk, test_support::SIZE, 1.0);
        let mut world = Self {
            replica,
            rt,
            clock: 1.0,
            after,
            typed: Vec::new(),
            pasted: Vec::new(),
            resized: Vec::new(),
        };
        world.frames(2);
        assert_eq!(world.shown(), Some(id(1)));
        world
    }

    /// One frame: the server answers, then the window polls and draws.
    fn frame(&mut self) {
        for frame in self.replica.serve(self.after) {
            match frame {
                FrameKind::InputKey { terminal_id, event } => {
                    if let Some(text) = event.text {
                        self.typed.push((terminal_id, text));
                    }
                }
                FrameKind::InputPaste { terminal_id, .. }
                | FrameKind::Command {
                    command: Command::ApplyInput { terminal_id, .. },
                    ..
                } => self.pasted.push(terminal_id),
                FrameKind::ResizeTerminal { terminal_id, .. } => self.resized.push(terminal_id),
                _ => {}
            }
        }
        self.clock += 1.0 / 120.0;
        let clock = self.clock;
        self.rt.update(move |desk, tx| {
            desk.poll(clock, tx);
        });
        self.rt.frame(1.0 / 120.0);
    }

    fn frames(&mut self, n: u32) {
        for _ in 0..n {
            self.frame();
        }
    }

    fn shown(&self) -> Option<ResourceId> {
        self.rt.state.shown_resource().cloned()
    }

    fn show(&mut self, n: u32, session: &str) {
        let session = session.to_owned();
        self.rt.update(move |desk, _| desk.show(&id(n), &session));
        self.rt.frame(1.0 / 120.0);
    }

    /// Frames until the shown pane changes, at most `most`.
    fn until_shown(&mut self, target: u32, most: u32, each: impl Fn(&Self)) -> u32 {
        for waited in 0..most {
            if self.shown() == Some(id(target)) {
                return waited;
            }
            each(self);
            self.frame();
        }
        panic!("{target} never showed");
    }

    /// What names the current session: the sidebar header's `current`,
    /// the drawn title bar caption, the window title and the keyboard's
    /// pane, each as the session it names.
    fn names(&self) -> [String; 4] {
        let desk = &self.rt.state;
        let caption = self
            .rt
            .elements()
            .iter()
            .filter(|e| e.path.contains("titlebar-lane"))
            .filter_map(|e| e.text.clone())
            .find(|text| text == "budget" || text == "s2")
            .unwrap_or_default();
        let title = desk.window_title().rsplit(" — ").next().unwrap_or_default();
        let keyboard = desk.keyboard().map(|(id, _)| id.clone());
        let topology = desk.connection.topology.as_ref().expect("a topology");
        let keyboard = keyboard
            .and_then(|id| topology.pane(&id))
            .and_then(|pane| topology.session(pane.session_id))
            .map_or_default(|session| session.name.clone());
        [
            desk.selected_session_name().unwrap_or_default(),
            caption,
            title.to_owned(),
            keyboard,
        ]
    }
}

fn all(name: &str) -> [String; 4] {
    std::array::from_fn(|_| name.to_owned())
}

#[test]
fn every_name_for_the_session_changes_in_the_frame_its_grid_lands() {
    let mut world = World::new(LATE);
    assert_eq!(world.names(), all("budget"));
    world.show(2, "s2");
    assert_eq!(
        world.rt.state.pending_switch(),
        Some((2, id(2))),
        "the click is pending"
    );
    let waited = world.until_shown(2, LATE + 4, |w| {
        assert_eq!(w.names(), all("budget"), "nothing runs ahead of the grid");
    });
    assert!(waited >= LATE - 1, "the server was late: {waited}");
    assert_eq!(world.names(), all("s2"), "all in the swap frame");
    assert_eq!(world.rt.state.pending_switch(), None);
}

#[test]
fn keys_typed_during_a_switch_wait_for_the_pane_it_lands_on() {
    let mut world = World::new(LATE);
    world.show(2, "s2");
    world.frames(4);
    for text in ["l", "s"] {
        world
            .rt
            .update(|desk, _| desk.send_typed(&Typed::Text(text.to_owned())));
        world.frame();
    }
    world.until_shown(2, LATE + 4, |_| {});
    world.frames(2);
    assert!(
        world.typed.iter().all(|(to, _)| *to == id(2)),
        "the pane being left got nothing: {:?}",
        world.typed
    );
    let text: String = world.typed.iter().map(|(_, text)| text.as_str()).collect();
    assert_eq!(text, "ls", "in order, once it showed");
}

#[test]
fn a_switch_another_replaces_drops_what_was_typed_for_it() {
    let mut world = World::new(LATE);
    world.show(2, "s2");
    world.frame();
    world
        .rt
        .update(|desk, _| desk.send_typed(&Typed::Text("x".to_owned())));
    // Back where it was before the first switch landed.
    world.show(1, "budget");
    world.frames(LATE + 4);
    assert_eq!(world.shown(), Some(id(1)));
    assert!(world.typed.is_empty(), "dropped: {:?}", world.typed);
}

#[test]
fn returning_to_a_pick_before_poll_does_not_resurrect_held_input() {
    let mut world = World::new(LATE);
    world.show(2, "s2");
    world.frame();
    world.rt.update(|desk, _| {
        desk.send_typed(&Typed::Text("stale".into()));
        assert!(desk.connection.opening.switch.held.is_some());
        desk.show(&id(1), "budget");
        desk.show(&id(2), "s2");
        desk.send_typed(&Typed::Text("fresh".into()));
    });
    world.until_shown(2, LATE + 4, |_| {});
    world.frames(2);
    let sent: String = world.typed.iter().map(|(_, text)| text.as_str()).collect();
    assert_eq!(sent, "fresh");
}

#[test]
fn a_new_connection_retires_input_held_for_a_pending_switch() {
    let mut world = World::new(LATE);
    world.show(2, "s2");
    world.frame();
    world.rt.update(|desk, _| {
        desk.send_typed(&Typed::Text("stale".into()));
        assert!(desk.connection.opening.switch.held.is_some());
        desk.connection.view_epoch += 1;
        desk.tend_held();
        assert!(desk.connection.opening.switch.held.is_none());
    });
}

#[test]
fn a_session_left_and_visited_again_shows_at_once_and_on_the_pane_left() {
    let mut world = World::new(4);
    world.show(4, "s2");
    world.until_shown(4, 12, |_| {});
    world.frames(2);
    world.show(1, "budget");
    assert_eq!(world.shown(), Some(id(1)), "home is always streamed");
    world.frames(2);
    world.rt.update(|desk, _| desk.show_session("s2"));
    assert_eq!(
        world.shown(),
        Some(id(4)),
        "warm, on the pane it was left on, in the frame of the click"
    );
}

#[test]
fn a_session_the_pointer_rests_on_is_ready_when_it_is_picked() {
    let mut world = World::new(4);
    world.rt.update(|desk, _| desk.prefetch_session("s2"));
    world.frames(6);
    assert_eq!(world.shown(), Some(id(1)), "a prefetch shows nothing");
    world.show(2, "s2");
    assert_eq!(world.shown(), Some(id(2)), "in the frame of the click");
}

#[test]
fn the_row_selects_at_the_click_and_goes_back_when_the_switch_fails() {
    // The server never answers.
    let mut world = World::new(u32::MAX / 2);
    world.show(2, "s2");
    assert_eq!(world.rt.state.selection_target(), Some(&id(2)));
    let parity = world.rt.state.selection_parity();
    world.frames(2);
    world.clock += 10.0;
    world.frames(2);
    let desk = &world.rt.state;
    assert_eq!(desk.selection_target(), Some(&id(1)), "back where it is");
    assert_ne!(desk.selection_parity(), parity, "fading back, not sliding");
    assert!(desk.switch_failed_for(&id(2)), "the row says so");
    let client = desk.connection.client.as_ref().expect("a client");
    assert_eq!(client.selected_session(), Some(1), "new panes go here");
}

#[test]
fn a_new_pane_while_connecting_says_so() {
    let replica = Replica::home_only(80, 24, 2, 1);
    let mut desk = replica.window();
    desk.connection.status = phux_client_runtime::control::Status::Connecting;
    assert!(!desk.can_create(), "the footer draws its buttons dimmed");
    desk.new_terminal();
    assert_eq!(
        test_support::notice(&desk),
        crate::desk::sessions::CONNECTING
    );
    desk.dismiss_notices(|_| true);
    desk.new_session();
    assert_eq!(
        test_support::notice(&desk),
        crate::desk::sessions::CONNECTING
    );
}

#[test]
fn composed_text_during_a_switch_waits_with_the_keys() {
    let mut world = World::new(LATE);
    world.show(2, "s2");
    world.frames(4);
    world.rt.update(|desk, _| {
        desk.send_typed(&Typed::Text("a".to_owned()));
        // A dead key's accent, the emoji picker, CJK: composed, not typed.
        assert!(desk.ime(&rune::Ime::Commit("é".to_owned())));
        desk.send_typed(&Typed::Text("b".to_owned()));
    });
    world.until_shown(2, LATE + 4, |_| {});
    world.frames(2);
    assert!(
        world.typed.iter().all(|(to, _)| *to == id(2)),
        "the pane being left got nothing: {:?}",
        world.typed
    );
    let text: String = world.typed.iter().map(|(_, text)| text.as_str()).collect();
    assert_eq!(text, "aéb", "one rule for all keyboard text, in order");
}

#[test]
fn a_paste_or_a_drop_during_a_switch_reaches_no_pane() {
    let mut world = World::new(LATE);
    world.show(2, "s2");
    world.frames(4);
    world.rt.update(|desk, _| {
        desk.send_paste(&id(1), "echo pasted");
        assert_eq!(
            test_support::notice(desk),
            super::SWITCHING_PASTE,
            "refused out loud"
        );
        desk.drop_files(&id(1), &[std::path::PathBuf::from("/tmp/dropped")]);
        desk.paste_from_host("from the host");
    });
    world.until_shown(2, LATE + 4, |_| {});
    world.frames(2);
    assert!(world.pasted.is_empty(), "pasted: {:?}", world.pasted);
    world
        .rt
        .update(|desk, _| desk.send_paste(&id(2), "echo landed"));
    world.frames(2);
    assert_eq!(world.pasted, vec![id(2)], "once landed, a paste goes");
}

#[test]
fn the_opening_spinner_never_blinks() {
    // Just past the wait that shows it: it would show for two frames.
    let mut world = World::new(24);
    world.show(2, "s2");
    let spinning = |w: &World| {
        w.rt.elements()
            .iter()
            .any(|e| e.path.contains("row-opening"))
    };
    let mut frames = Vec::new();
    for _ in 0..120 {
        world.frame();
        frames.push(spinning(&world));
    }
    assert_eq!(world.shown(), Some(id(2)), "landed");
    let first = frames.iter().position(|s| *s).expect("the spinner showed");
    let shown = frames[first..].iter().take_while(|s| **s).count();
    assert!(shown >= 41, "on for {shown} frames, not a blink");
    assert!(!frames.last().copied().unwrap_or(true), "and then gone");
}

#[test]
fn a_prefetch_resizes_nothing_until_its_session_is_picked() {
    let mut world = World::new(4);
    world.rt.update(|desk, _| desk.prefetch_session("s2"));
    world.frames(6);
    assert_eq!(world.rt.state.prefetched(), Some(&id(2)));
    assert!(
        !world.resized.contains(&id(2)),
        "its program and other viewers see nothing: {:?}",
        world.resized
    );
    world.show(2, "s2");
    assert_eq!(world.shown(), Some(id(2)), "in the frame of the click");
    world.frames(2);
    assert!(
        world.resized.contains(&id(2)),
        "opened, it takes the window"
    );
    let client = world.rt.state.connection.client.clone().expect("a client");
    assert!(!client.with_control(|c| c.is_prefetched(&id(2))));
}

#[test]
fn a_prefetch_nobody_picks_ends() {
    let mut world = World::new(4);
    world
        .rt
        .update(|desk, tx| desk.hover_session("s2", true, tx));
    world.frames(24);
    assert_eq!(world.rt.state.prefetched(), Some(&id(2)), "rested on");
    let client = world.rt.state.connection.client.clone().expect("a client");
    assert!(client.with_control(|c| c.is_prefetched(&id(2))));
    world
        .rt
        .update(|desk, tx| desk.hover_session("s2", false, tx));
    world.clock += 1.5;
    world.frames(2);
    assert_eq!(world.rt.state.prefetched(), None, "the pointer left");
    assert!(!client.with_control(|c| c.is_prefetched(&id(2))));
    assert_eq!(world.shown(), Some(id(1)));
}

#[test]
fn a_new_title_in_the_same_session_is_new_text_in_place() {
    let mut world = World::new(4);
    world.replica.feed("\x1b]2;vim\x07");
    world.frames(30);
    let caption = |w: &World| -> Vec<String> {
        w.rt.elements()
            .iter()
            .filter(|e| e.path.contains("titlebar-place"))
            .filter_map(|e| e.text.clone())
            .collect()
    };
    assert_eq!(caption(&world), ["budget", "vim"]);
    // A program retitling itself, as an agent's spinner does.
    for title in ["top", "htop", "top"] {
        world.replica.feed(&format!("\x1b]2;{title}\x07"));
        for _ in 0..4 {
            world.frame();
            let words = caption(&world);
            assert!(
                words.len() <= 2,
                "one session name, one title, never two of either: {words:?}"
            );
        }
        assert_eq!(caption(&world), ["budget", title]);
    }
}

mod buffered_probe {
    use super::{LATE, Typed, World, id};
    use crate::desk::input::{replace, resize};

    fn waiting_a() -> (World, [u64; 2], [u16; 2]) {
        let mut world = World::new(LATE);
        let client = world.replica.client.clone();
        let (ids, size) = resize(&client, &id(1));
        assert!(client.input_waits(&id(1)));
        world.rt.update(|desk, _| {
            desk.send_typed(&Typed::Text("a".to_owned()));
            assert!(desk.connection.opening.waiting.is_some());
        });
        (world, ids, size)
    }

    #[test]
    fn buffered_before_switch_never_retargets_to_the_next_session() {
        let (mut world, ids, size) = waiting_a();
        let client = world.replica.client.clone();
        replace(&client, &id(1), ids, size);
        assert!(client.input_ready(&id(1)));
        world.show(2, "s2");
        assert_eq!(world.shown(), Some(id(1)));
        assert_eq!(world.rt.state.pending_switch(), Some((2, id(2))));
        assert!(world.rt.state.connection.opening.waiting.is_some());
        world.frame();
        assert!(world.rt.state.switching_session());
        world.rt.update(|desk, _| {
            desk.send_typed(&Typed::Text(String::new()));
            assert!(desk.connection.opening.switch.held.is_none());
            assert!(desk.ime(&rune::Ime::Commit("b".to_owned())));
        });
        world.until_shown(2, LATE + 4, |_| {});
        world.frames(2);
        assert_only_b(&world);
    }

    fn assert_only_b(world: &World) {
        assert!(world.pasted.is_empty());
        assert!(world.rt.state.connection.opening.waiting.is_none());
        assert_eq!(world.rt.state.input_refusals, 1, "only A was refused");
        assert_eq!(world.typed, vec![(id(2), "b".to_owned())]);
    }

    #[test]
    fn buffered_unready_a_must_not_swallow_b_when_b_lands() {
        let (mut world, _, _) = waiting_a();
        let client = world.replica.client.clone();
        world.show(2, "s2");
        assert_eq!(world.rt.state.pending_switch(), Some((2, id(2))));
        assert!(world.rt.state.switching_session());
        world.rt.update(|desk, _| {
            assert!(desk.ime(&rune::Ime::Commit("b".to_owned())));
        });
        world.until_shown(2, LATE + 4, |w| {
            assert_eq!(w.shown(), Some(id(1)));
            assert!(!client.input_ready(&id(1)));
            assert!(w.typed.is_empty());
        });
        assert!(!client.input_ready(&id(1)));
        world.frames(3);
        assert_only_b(&world);
    }
}
