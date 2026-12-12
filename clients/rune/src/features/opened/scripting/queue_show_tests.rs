//! `show` from a script: it resumes only once the exact session it asked
//! for is on screen, and what scripts read is current when they resume.

use std::sync::{Arc, Mutex};

use phux_client_runtime::control::SessionDescriptor;
use phux_protocol::ids::ResourceId;

use crate::desk::Desk;
use crate::test_support::{self, terminal::Replica};

use super::*;

/// Frames a switch waits for its stream: 0.4 s at 120 Hz.
const LATE: u32 = 48;
/// Frames a stream is never served in.
const NEVER: u32 = 10_000;

/// What a reply heard, and the session scripts read as current inside it.
type Seen = Arc<Mutex<Vec<(Answer, Option<String>)>>>;

fn view_current() -> Option<String> {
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
fn watcher() -> (Seen, impl Fn() -> Reply) {
    let seen: Seen = Arc::new(Mutex::new(Vec::new()));
    let sink = seen.clone();
    let reply = move || -> Reply {
        let sink = sink.clone();
        Box::new(move |answer| sink.lock().unwrap().push((answer, view_current())))
    };
    (seen, reply)
}

fn id(n: u32) -> ResourceId {
    ResourceId::local(n)
}

fn answers(seen: &Seen) -> Vec<(Answer, Option<String>)> {
    seen.lock().unwrap().clone()
}

/// The last answer a reply heard, without what scripts read beside it.
fn last_error(seen: &Seen) -> Option<Answer> {
    answers(seen).last().map(|(answer, _)| answer.clone())
}

/// A window on `budget` (terminals 1 and 3) beside `s2` (2 and 4), whose
/// server answers every stream request `after` frames late.
struct World {
    replica: Replica,
    rt: rune::Runtime<Desk>,
    clock: f64,
    after: u32,
}

impl World {
    fn new(after: u32) -> Self {
        Self::with_shape(after, Replica::home_only(80, 24, 4, 2))
    }

    fn with_shape(after: u32, replica: Replica) -> Self {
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

    fn frame(&mut self) {
        self.advance(1.0 / 120.0);
    }

    fn frames(&mut self, n: u32) {
        for _ in 0..n {
            self.frame();
        }
    }

    fn advance(&mut self, delta: f64) {
        for _ in self.replica.serve(self.after) {}
        self.clock += delta;
        let clock = self.clock;
        self.rt.update(move |desk, tx| {
            desk.poll(clock, tx);
        });
        self.rt.frame(delta);
    }

    /// Poll once without letting the server answer anything.
    fn poll_only(&mut self) {
        self.clock += 1.0 / 120.0;
        let clock = self.clock;
        self.rt.update(move |desk, tx| {
            desk.poll(clock, tx);
        });
        self.rt.frame(1.0 / 120.0);
    }

    fn shown(&self) -> Option<ResourceId> {
        self.rt.state.shown_resource().cloned()
    }

    fn queue(&mut self, request: Request, reply: Reply) {
        self.rt
            .update(move |desk, _| desk.queue_script(request, reply));
    }

    fn scripts(&self) -> usize {
        self.rt.state.features.opened.scripts.len()
    }
}

/// Queue `show name`, poll once, and return what its reply will hear.
fn pending_show(world: &mut World, name: &str) -> Seen {
    let (seen, reply) = watcher();
    let request = Request::Show {
        session: Some(name.to_owned()),
    };
    world.queue(request, reply());
    world.frame();
    seen
}

/// Drive frames until a pending show answers, at most `most`.
fn answer_within(world: &mut World, seen: &Seen, most: u32) -> bool {
    for _ in 0..most {
        if !answers(seen).is_empty() {
            return true;
        }
        world.frame();
    }
    !answers(seen).is_empty()
}

fn edit_sessions(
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

#[test]
fn a_pending_show_answers_only_in_the_frame_its_pane_lands() {
    let mut world = World::new(LATE);
    let seen = pending_show(&mut world, "s2");
    assert!(answers(&seen).is_empty(), "still showing budget");
    assert_eq!(world.scripts(), 1, "kept waiting");
    assert_eq!(world.shown(), Some(id(1)));
    let mut landed = false;
    for _ in 0..(LATE + 8) {
        let before = world.shown();
        world.frame();
        if !answers(&seen).is_empty() {
            assert_eq!(before, Some(id(1)), "answered before its pane landed");
            assert_eq!(world.shown(), Some(id(2)), "answered in the landing frame");
            landed = true;
            break;
        }
    }
    assert!(landed, "the switch landed");
    let heard = answers(&seen);
    assert_eq!(heard.len(), 1, "answered once");
    assert_eq!(heard[0].0, Ok(None));
    #[cfg(target_os = "macos")]
    assert_eq!(
        heard[0].1.as_deref(),
        Some("s2"),
        "VIEW already names s2 before the reply"
    );
    assert_eq!(world.scripts(), 0);
}

#[test]
fn warm_shows_answer_at_once_and_publish_view_first() {
    let mut world = World::new(LATE);
    let landing = pending_show(&mut world, "s2");
    assert!(answer_within(&mut world, &landing, LATE + 8));

    for (name, shown) in [("s2", 2), ("budget", 1)] {
        let (seen, reply) = watcher();
        let request = Request::Show {
            session: Some(name.to_owned()),
        };
        world.queue(request, reply());
        world.frame();
        let heard = answers(&seen);
        assert_eq!(heard.len(), 1, "{name} answers at once: {heard:?}");
        assert_eq!(heard[0].0, Ok(None));
        assert_eq!(world.shown(), Some(id(shown)));
        #[cfg(target_os = "macos")]
        assert_eq!(
            heard[0].1.as_deref(),
            Some(name),
            "VIEW updated before {name}'s reply"
        );
    }
}

#[test]
fn an_empty_session_answers_once_its_attach_lands() {
    let mut world = World::with_shape(LATE, Replica::home_only(80, 24, 3, 3));
    // The server still knows s3, but it has no pane for the window to show:
    // showing it attaches the session and drops the old session's pane.
    world.rt.update(|desk, _| {
        let topology = desk
            .connection
            .topology
            .as_mut()
            .expect("the fixture lists sessions");
        topology.panes.retain(|pane| pane.session_id != 3);
    });
    let seen = pending_show(&mut world, "s3");
    assert!(answers(&seen).is_empty(), "its attach is still pending");
    assert!(
        answer_within(&mut world, &seen, LATE + 8),
        "the empty session's attach lands"
    );
    let heard = answers(&seen);
    assert_eq!(heard.len(), 1);
    assert_eq!(heard[0].0, Ok(None));
    assert_eq!(world.shown(), None, "the old session's pane is gone");
    #[cfg(target_os = "macos")]
    assert_eq!(
        heard[0].1.as_deref(),
        Some("s3"),
        "VIEW names the empty session"
    );
}

#[test]
fn a_host_switch_or_client_replacement_cancels_without_replay() {
    let mut world = World::new(LATE);
    let seen = pending_show(&mut world, "s2");
    world
        .rt
        .update(|desk, _| desk.machines.current = Some("other".to_owned()));
    world.poll_only();
    assert_eq!(
        last_error(&seen),
        Some(Err(
            "phux switched away before it could show session s2.".to_owned()
        ))
    );
    world.frames(4);
    assert_eq!(answers(&seen).len(), 1, "a host switch never replays");

    let mut world = World::new(LATE);
    let seen = pending_show(&mut world, "s2");
    let replacement = Replica::home_only(80, 24, 4, 2);
    world.rt.update(move |desk, _| {
        desk.connection.client = Some(replacement.client);
    });
    world.poll_only();
    assert_eq!(
        last_error(&seen),
        Some(Err(
            "phux switched away before it could show session s2.".to_owned()
        ))
    );
    world.frames(4);
    assert_eq!(answers(&seen).len(), 1, "a replacement never replays");
}

#[test]
fn a_new_server_incarnation_cancels_instead_of_matching_a_name() {
    let mut world = World::new(LATE);
    let seen = pending_show(&mut world, "s2");
    world.replica.replace_server(2);
    world.poll_only();
    assert_eq!(
        last_error(&seen),
        Some(Err(
            "phux switched away before it could show session s2.".to_owned()
        ))
    );
    assert_eq!(answers(&seen).len(), 1);
}

#[test]
fn a_removed_renamed_or_reincarnated_target_is_an_error() {
    let mut removed = World::new(LATE);
    let seen = pending_show(&mut removed, "s2");
    edit_sessions(&mut removed, |sessions| {
        sessions.retain(|session| session.id != 2);
    });
    removed.poll_only();
    assert_eq!(
        last_error(&seen),
        Some(Err(
            "Session s2 changed before phux could show it.".to_owned()
        ))
    );

    let mut renamed = World::new(LATE);
    let seen = pending_show(&mut renamed, "s2");
    edit_sessions(&mut renamed, |sessions| {
        sessions
            .iter_mut()
            .find(|session| session.id == 2)
            .expect("s2 is listed")
            .name = "s2-renamed".to_owned();
    });
    renamed.poll_only();
    assert_eq!(
        last_error(&seen),
        Some(Err(
            "Session s2 changed before phux could show it.".to_owned()
        ))
    );

    // The server reuses no live id for a different session, but a new
    // incarnation gets a new one; a durable key that changed says so too.
    let mut reincarnated = World::new(LATE);
    let seen = pending_show(&mut reincarnated, "s2");
    edit_sessions(&mut reincarnated, |sessions| {
        let session = sessions
            .iter_mut()
            .find(|session| session.id == 2)
            .expect("s2 is listed");
        session.id = 20;
        session.key = phux_protocol::ids::SessionKey::new([9; 16]);
    });
    reincarnated.poll_only();
    assert_eq!(
        last_error(&seen),
        Some(Err(
            "Session s2 changed before phux could show it.".to_owned()
        ))
    );

    let mut rekeyed = World::new(LATE);
    let seen = pending_show(&mut rekeyed, "s2");
    edit_sessions(&mut rekeyed, |sessions| {
        sessions
            .iter_mut()
            .find(|session| session.id == 2)
            .expect("s2 is listed")
            .key = phux_protocol::ids::SessionKey::new([9; 16]);
    });
    rekeyed.poll_only();
    assert_eq!(
        last_error(&seen),
        Some(Err(
            "Session s2 changed before phux could show it.".to_owned()
        ))
    );
}

#[test]
fn a_superseding_selection_cancels_and_a_late_stream_never_answers_twice() {
    let mut world = World::new(LATE);
    let seen = pending_show(&mut world, "s2");
    world.rt.update(|desk, _| desk.show(&id(1), "budget"));
    world.poll_only();
    assert_eq!(
        last_error(&seen),
        Some(Err("Showing session s2 was cancelled.".to_owned()))
    );
    // The stream it waited for still arrives: it must not answer again.
    world.frames(LATE + 8);
    assert_eq!(answers(&seen).len(), 1);
    assert_eq!(world.shown(), Some(id(1)));
}

#[test]
fn a_stalled_stream_fails_at_its_switch_deadline_not_patience() {
    let mut world = World::new(NEVER);
    let seen = pending_show(&mut world, "s2");
    let started = world.clock;
    let mut answered = false;
    for _ in 0..40 {
        world.advance(0.25);
        if !answers(&seen).is_empty() {
            answered = true;
            break;
        }
    }
    assert!(answered, "a stalled switch fails on its own deadline");
    assert!(
        world.clock - started < PATIENCE,
        "before the script's own PATIENCE"
    );
    assert_eq!(
        last_error(&seen),
        Some(Err("phux couldn't show session s2.".to_owned()))
    );
}

#[test]
fn a_window_closing_while_a_show_is_pending_answers_once() {
    let mut world = World::new(LATE);
    let seen = pending_show(&mut world, "s2");
    drop(world);
    assert_eq!(
        last_error(&seen),
        Some(Err("phux closed before it could do that.".to_owned()))
    );
    assert_eq!(answers(&seen).len(), 1);
}

#[test]
fn one_patience_budget_counts_the_wait_before_the_sessions_are_known() {
    let replica = Replica::home_only(80, 24, 4, 2);
    let mut desk = crate::test_support::window();
    // A client that never attached still gets its scripts polled, so the
    // wait before the sessions are known starts the one budget.
    desk.connection.client = Some(std::sync::Arc::new(phux_client_runtime::Runtime::embedded(
        phux_client_runtime::control::ControlOptions::default(),
    )));
    let mut rt = test_support::app(desk, test_support::SIZE, 1.0);
    let (seen, reply) = watcher();
    let request = Request::Show {
        session: Some("s2".to_owned()),
    };
    rt.update(move |desk, _| desk.queue_script(request, reply()));
    rt.update(|desk, tx| {
        desk.poll(100.0, tx);
    });
    assert!(answers(&seen).is_empty(), "no sessions yet");
    rt.update(move |desk, tx| {
        replica.attach(desk);
        desk.connection.status = replica.client.status();
        desk.connection.topology = replica.client.topology();
        desk.poll(129.0, tx);
    });
    assert!(
        answers(&seen).is_empty(),
        "the budget started before the sessions arrived and never resets"
    );
    rt.update(|desk, tx| {
        desk.poll(130.0, tx);
    });
    assert_eq!(
        last_error(&seen),
        Some(Err(
            "phux asked to show session s2, but it never appeared.".to_owned()
        ))
    );
}

#[cfg(target_os = "macos")]
#[test]
fn a_window_that_cannot_speak_keeps_the_published_view() {
    let mut world = World::new(LATE);
    let sentinel = View {
        sessions: vec![Session {
            id: "99".to_owned(),
            name: "sentinel".to_owned(),
        }],
        current: Some("sentinel".to_owned()),
    };
    super::super::publish(sentinel);
    // Another window is in front: this one may not speak for the app.
    let app = rune::App::new(crate::app_spec((320.0, 160.0), (320.0, 160.0)));
    crate::desk::windows::register("other", app.handle());
    world.rt.update(|desk, _| desk.quick_fixture(true));
    let seen = pending_show(&mut world, "s2");
    assert!(answer_within(&mut world, &seen, LATE + 8));
    assert_eq!(answers(&seen)[0].0, Ok(None));
    super::super::objects::install();
    let object =
        super::super::objects::get(c"phuxScriptCurrentSession").expect("a current session");
    assert_eq!(
        super::super::objects::session_name(&object).as_deref(),
        Some("sentinel"),
        "a window that may not speak leaves the published VIEW alone"
    );
}
