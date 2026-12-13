//! Shared fixture for the scripted `show` tests.

use std::sync::{Arc, Mutex};

use phux_client_core::layout::LayoutNode;
use phux_client_runtime::control::SessionDescriptor;
use phux_protocol::ids::ResourceId;

use crate::desk::Desk;
use crate::test_support::{self, terminal::Replica};

use super::*;

/// Frames a switch waits for its stream: 0.4 s at 120 Hz.
pub(super) const LATE: u32 = 48;
/// Frames a stream is never served in.
pub(super) const NEVER: u32 = 10_000;

/// What a reply heard, and the session scripts read as current inside it.
pub(super) type Seen = Arc<Mutex<Vec<(Answer, Option<String>)>>>;

pub(super) fn view_current() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let object = super::super::objects::get(c"phuxScriptCurrentSession")?;
        super::super::objects::session_name(&object)
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// The answers replies hear, captured where each reply runs.
pub(super) fn watcher() -> (Seen, impl Fn() -> Reply) {
    let seen: Seen = Arc::new(Mutex::new(Vec::new()));
    let sink = seen.clone();
    let reply = move || -> Reply {
        let sink = sink.clone();
        Box::new(move |answer| sink.lock().unwrap().push((answer, view_current())))
    };
    (seen, reply)
}

pub(super) fn id(n: u32) -> ResourceId {
    ResourceId::local(n)
}

pub(super) fn answers(seen: &Seen) -> Vec<(Answer, Option<String>)> {
    seen.lock().unwrap().clone()
}

/// The last answer a reply heard, without what scripts read beside it.
pub(super) fn last_error(seen: &Seen) -> Option<Answer> {
    answers(seen).last().map(|(answer, _)| answer.clone())
}

/// A window on `budget` (terminals 1 and 3) beside `s2` (2 and 4), whose
/// server answers every stream request `after` frames late.
pub(super) struct World {
    pub(super) replica: Replica,
    pub(super) rt: rune::Runtime<Desk>,
    pub(super) clock: f64,
    pub(super) after: u32,
}

impl World {
    pub(super) fn new(after: u32) -> Self {
        Self::with_shape(after, Replica::home_only(80, 24, 4, 2))
    }

    pub(super) fn with_shape(after: u32, replica: Replica) -> Self {
        let mut desk = replica.window();
        desk.show(&id(1), "budget");
        let rt = test_support::app(desk, test_support::SIZE, 1.0);
        let mut world = Self {
            replica,
            rt,
            clock: 1.0,
            after,
        };
        world.frames(2);
        assert_eq!(world.shown(), Some(id(1)), "budget is on screen");
        world
    }

    pub(super) fn frame(&mut self) {
        self.advance(1.0 / 120.0);
    }

    pub(super) fn frames(&mut self, n: u32) {
        for _ in 0..n {
            self.frame();
        }
    }

    pub(super) fn advance(&mut self, delta: f64) {
        for _ in self.replica.serve(self.after) {}
        self.clock += delta;
        let clock = self.clock;
        self.rt.update(move |desk, tx| {
            desk.poll(clock, tx);
        });
        self.rt.frame(delta);
    }

    /// Poll once without letting the server answer anything.
    pub(super) fn poll_only(&mut self) {
        self.clock += 1.0 / 120.0;
        let clock = self.clock;
        self.rt.update(move |desk, tx| {
            desk.poll(clock, tx);
        });
        self.rt.frame(1.0 / 120.0);
    }

    pub(super) fn shown(&self) -> Option<ResourceId> {
        self.rt.state.shown_resource().cloned()
    }

    /// The single pane the painted layout actually contains.
    pub(super) fn layout(&self) -> Option<ResourceId> {
        match self.rt.state.connection.layout.as_ref()? {
            LayoutNode::Leaf(id) => Some(id.clone()),
            LayoutNode::Split { .. } => None,
        }
    }

    pub(super) fn wake_deadline(&self) -> Option<f64> {
        self.rt.wake_deadline()
    }

    pub(super) fn queue(&mut self, request: Request, reply: Reply) {
        self.rt
            .update(move |desk, _| desk.queue_script(request, reply));
    }

    pub(super) fn scripts(&self) -> usize {
        self.rt.state.features.opened.scripts.len()
    }
}

/// Queue `show name`, poll once, and return what its reply will hear.
pub(super) fn pending_show(world: &mut World, name: &str) -> Seen {
    let (seen, reply) = watcher();
    let request = Request::Show {
        session: Some(name.to_owned()),
    };
    world.queue(request, reply());
    world.frame();
    seen
}

/// Drive frames until a pending show answers, at most `most`.
pub(super) fn answer_within(world: &mut World, seen: &Seen, most: u32) -> bool {
    for _ in 0..most {
        if !answers(seen).is_empty() {
            return true;
        }
        world.frame();
    }
    !answers(seen).is_empty()
}

pub(super) fn edit_sessions(
    world: &mut World,
    edit: impl FnOnce(&mut Vec<SessionDescriptor>) + Send + 'static,
) {
    world.rt.update(move |desk, _| {
        let topology = desk
            .connection
            .topology
            .as_mut()
            .expect("the fixture lists sessions");
        edit(&mut topology.sessions);
    });
}

/// Publishes a sentinel and restores the empty view when the test leaves,
/// including on panic.
#[cfg(target_os = "macos")]
pub(super) struct ViewGuard;

#[cfg(target_os = "macos")]
impl ViewGuard {
    pub(super) fn sentinel() -> Self {
        super::super::publish(View {
            sessions: vec![Session {
                id: "99".to_owned(),
                name: "sentinel".to_owned(),
            }],
            current: Some("sentinel".to_owned()),
        });
        Self
    }
}

#[cfg(target_os = "macos")]
impl Drop for ViewGuard {
    fn drop(&mut self) {
        super::super::publish(View::default());
    }
}

/// Unregisters a temporary front-window entry when the test leaves, even on
/// panic.
#[cfg(target_os = "macos")]
pub(super) struct OtherWindowGuard {
    desk: Option<Desk>,
}

#[cfg(target_os = "macos")]
impl OtherWindowGuard {
    pub(super) fn registered() -> Self {
        let app = rune::App::new(crate::app_spec((320.0, 160.0), (320.0, 160.0)));
        crate::desk::windows::register("other", app.handle());
        let mut desk = test_support::window();
        desk.machines.extra = Some("other".to_owned());
        Self { desk: Some(desk) }
    }
}

#[cfg(target_os = "macos")]
impl Drop for OtherWindowGuard {
    fn drop(&mut self) {
        if let Some(mut desk) = self.desk.take() {
            desk.window_closed(&mut Tx::default());
        }
    }
}
