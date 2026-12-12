//! Fences, qualification, wakes, retirement, and edge cases for scripted
//! `show`; split from the behavior tests to stay inside the file budget.

use std::sync::Arc;

use phux_client_runtime::Runtime;
use phux_protocol::ids::{ResourceId, SessionKey};

use crate::desk::Desk;
use crate::test_support::server::{bare_pane, bare_session};
use crate::test_support::terminal::Replica;

use super::show::{Showing, ShowingState};
use super::show_fixture::*;
use super::*;

/// Publishes a sentinel and restores the empty view when the test leaves,
/// including on panic.
#[cfg(target_os = "macos")]
struct ViewGuard;

#[cfg(target_os = "macos")]
impl ViewGuard {
    fn sentinel() -> Self {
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
struct OtherWindowGuard {
    desk: Option<Desk>,
}

impl OtherWindowGuard {
    fn registered() -> Self {
        let app = rune::App::new(crate::app_spec((320.0, 160.0), (320.0, 160.0)));
        crate::desk::windows::register("other", app.handle());
        let mut desk = crate::test_support::window();
        desk.machines.extra = Some("other".to_owned());
        Self { desk: Some(desk) }
    }
}

impl Drop for OtherWindowGuard {
    fn drop(&mut self) {
        if let Some(mut desk) = self.desk.take() {
            desk.window_closed(&mut Tx::default());
        }
    }
}

#[test]
fn an_unattached_show_never_touches_a_listed_cold_or_warm_pane() {
    let mut desk = crate::test_support::window();
    desk.connection.client = Some(Arc::new(Runtime::embedded(
        phux_client_runtime::control::ControlOptions::default(),
    )));
    desk.connection.topology = Some(crate::desk::topology(
        vec![bare_session(1, "work")],
        vec![bare_pane(1, 1, "work")],
    ));
    desk.connection.others.insert(ResourceId::local(1), None);
    let error = desk
        .scripted(
            &Request::Show {
                session: Some("work".to_owned()),
            },
            &mut Tx::default(),
        )
        .unwrap_err();
    assert_eq!(error, "phux couldn't show session work.");
    assert!(desk.connection.wanted.is_none(), "no switch was requested");
    assert!(desk.shown_resource().is_none(), "no pane was swapped");
    assert!(
        desk.connection.others.contains_key(&ResourceId::local(1)),
        "the retained pane is untouched"
    );

    let (seen, reply) = watcher();
    let tx = &mut Tx::default();
    desk.queue_script(
        Request::Show {
            session: Some("work".to_owned()),
        },
        reply(),
    );
    assert!(!desk.follow_scripts(0.0, tx), "waiting before patience");
    assert!(
        desk.follow_scripts(30.0, tx),
        "the timeout fallthrough answers"
    );
    assert_eq!(
        last_error(&seen),
        Some(Err("phux couldn't show session work.".to_owned()))
    );
    assert!(
        desk.connection.wanted.is_none(),
        "fallthrough mutated nothing"
    );
    assert!(desk.shown_resource().is_none());
}

#[test]
fn a_live_epoch_not_yet_observed_cannot_bind_the_cached_topology() {
    let mut world = World::new(LATE);
    world.replica.replace_server(2);
    assert!(
        !world.rt.state.view_is_qualified(),
        "the new HELLO is unseen"
    );
    world.rt.update(|desk, tx| {
        let error = desk
            .scripted(
                &Request::Show {
                    session: Some("s2".to_owned()),
                },
                tx,
            )
            .unwrap_err();
        assert_eq!(error, "phux couldn't show session s2.");
        assert!(desk.connection.wanted.is_none());
        assert_eq!(desk.shown_resource(), Some(&id(1)));
    });
}

#[test]
fn a_pending_show_arms_a_deadline_without_busy_zero_wakes() {
    let mut world = World::new(LATE);
    let _seen = pending_show(&mut world, "s2");
    let immediate = world.wake_deadline().expect("transition asks for a poll");
    world.poll_only();
    let pending = world.wake_deadline().expect("pending show arms patience");
    assert!(
        pending > immediate + 0.05,
        "the transition wake is followed by a future deadline: {immediate} then {pending}"
    );
    world.poll_only();
    let again = world.wake_deadline().expect("deadline stays armed");
    assert!(
        again + 0.05 >= pending,
        "a pending poll does not reset to an immediate wake: {pending} then {again}"
    );
}

#[test]
fn before_poll_cancels_a_stale_showing_but_keeps_creating() {
    let mut world = World::new(LATE);
    let seen = pending_show(&mut world, "s2");
    let (creating, reply) = watcher();
    world.rt.update(move |desk, _| {
        desk.features.opened.scripts.push(Script {
            request: Request::NewSession {
                name: Some("later".to_owned()),
                folder: None,
            },
            reply: Some(reply()),
            since: Some(0.0),
            creating: Some("later".to_owned()),
            showing: None,
        });
        desk.connection.client = None;
        assert!(crate::features::before_poll(desk));
    });
    assert_eq!(
        last_error(&seen),
        Some(Err(
            "phux switched away before it could show session s2.".to_owned()
        ))
    );
    assert!(answers(&creating).is_empty(), "creating keeps its old path");
    assert_eq!(world.scripts(), 1, "only the showing script was retired");
}

#[test]
fn a_stalled_show_from_an_empty_screen_fails_at_the_first_frame_deadline() {
    let mut world = World::with_shape(LATE, Replica::home_only(80, 24, 3, 3));
    world.rt.update(|desk, _| {
        let topology = desk
            .connection
            .topology
            .as_mut()
            .expect("the fixture lists sessions");
        topology.panes.retain(|pane| pane.session_id != 3);
    });
    let empty = pending_show(&mut world, "s3");
    assert!(answer_within(&mut world, &empty, LATE + 8));
    assert_eq!(answers(&empty)[0].0, Ok(None));
    assert_eq!(world.shown(), None);
    assert_eq!(world.layout(), None);

    world.after = NEVER;
    let seen = pending_show(&mut world, "s2");
    assert!(answers(&seen).is_empty(), "the cold pane is still pending");
    let started = world.clock;
    for _ in 0..40 {
        world.advance(0.25);
        if !answers(&seen).is_empty() {
            break;
        }
    }
    assert!(
        world.clock - started < 20.0,
        "the 8 s first-frame deadline precedes the real check"
    );
    assert_eq!(
        last_error(&seen),
        Some(Err("phux couldn't show session s2.".to_owned()))
    );
    assert_ne!(answers(&seen)[0].0, Ok(None), "no empty-session fallback");
}

#[test]
fn a_refused_intent_is_stalled_and_never_becomes_an_empty_show() {
    let mut world = World::new(LATE);
    world.replica.replace_server(2);
    let target = id(2);
    world.rt.update(move |desk, _| {
        // The cached topology and view epoch are stale against the new live
        // client, so the intent refuses its source instead of waiting.
        desk.show_session("s2");
        assert!(
            desk.opening_stalled(Some(&target)),
            "a refused intent is recognized as stalled before 8 s"
        );
    });
}

#[test]
fn an_optional_session_key_is_none_stable_and_cancels_on_enrichment() {
    let mut world = World::new(LATE);
    world.rt.update(|desk, _| {
        let client = desk.connection.client.clone().expect("a client");
        let (epoch, server_id) = desk.qualified_view_identity().expect("qualified");
        let showing = Showing {
            name: "s2".to_owned(),
            session_id: 2,
            session_key: None,
            client: Arc::downgrade(&client),
            machine: None,
            server_label: None,
            server_id,
            epoch,
            state: ShowingState::Session,
        };
        {
            let topology = desk.connection.topology.as_mut().expect("a topology");
            topology
                .sessions
                .iter_mut()
                .find(|session| session.id == 2)
                .expect("s2 is listed")
                .key = None;
        }
        assert!(
            desk.showing_target_intact(&showing),
            "None -> None stays the same target"
        );
        {
            let topology = desk.connection.topology.as_mut().expect("a topology");
            topology
                .sessions
                .iter_mut()
                .find(|session| session.id == 2)
                .expect("s2 is listed")
                .key = SessionKey::new([9; 16]);
        }
        assert!(
            !desk.showing_target_intact(&showing),
            "None -> Some is an enrichment, not a reason to replay"
        );
    });
}

#[test]
fn a_bare_show_none_publishes_view_before_its_reply() {
    let mut world = World::new(LATE);
    let (seen, reply) = watcher();
    world.queue(Request::Show { session: None }, reply());
    world.frame();
    let heard = answers(&seen);
    assert_eq!(heard.len(), 1);
    assert_eq!(heard[0].0, Ok(None));
    #[cfg(target_os = "macos")]
    assert_eq!(
        heard[0].1.as_deref(),
        Some("budget"),
        "VIEW is current before the bare show resumes"
    );
}

#[test]
fn overlapping_shows_cancel_the_superseded_show_once() {
    let mut world = World::new(LATE);
    let (first, first_reply) = watcher();
    let (second, second_reply) = watcher();
    world.queue(
        Request::Show {
            session: Some("s2".to_owned()),
        },
        first_reply(),
    );
    world.queue(
        Request::Show {
            session: Some("budget".to_owned()),
        },
        second_reply(),
    );
    for _ in 0..(LATE + 8) {
        world.frame();
        if !answers(&first).is_empty() && !answers(&second).is_empty() {
            break;
        }
    }
    assert_eq!(answers(&first).len(), 1, "the superseded show answers once");
    assert_eq!(
        last_error(&first),
        Some(Err("Showing session s2 was cancelled.".to_owned()))
    );
    assert_eq!(answers(&second)[0].0, Ok(None), "the later selection wins");
}

#[cfg(target_os = "macos")]
#[test]
fn a_phone_window_that_cannot_speak_keeps_the_published_view() {
    let _view = ViewGuard::sentinel();
    let mut desk = crate::test_support::window().with_phone(true);
    desk.sync_script_view();
    assert_eq!(view_current().as_deref(), Some("sentinel"));
}

#[cfg(target_os = "macos")]
#[test]
fn a_window_behind_keeps_the_published_view() {
    let _view = ViewGuard::sentinel();
    let _other = OtherWindowGuard::registered();
    let mut desk = crate::test_support::window();
    desk.sync_script_view();
    assert_eq!(
        view_current().as_deref(),
        Some("sentinel"),
        "a window that is not in front leaves the published VIEW alone"
    );
}
