//! A switch between sessions against a server that streams another
//! session's pane only once the window asks, and answers late.

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::FrameKind;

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
        };
        world.frames(2);
        assert_eq!(world.shown(), Some(id(1)));
        world
    }

    /// One frame: the server answers, then the window polls and draws.
    fn frame(&mut self) {
        for frame in self.replica.serve(self.after) {
            if let FrameKind::InputKey { terminal_id, event } = frame
                && let Some(text) = event.text
            {
                self.typed.push((terminal_id, text));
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
