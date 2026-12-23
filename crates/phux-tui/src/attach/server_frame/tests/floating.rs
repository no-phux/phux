//! A retained floating overlay on its process's exit.

use phux_protocol::wire::frame::{ControlAction, ResourceLifecycle};

use super::*;

fn exited(status: i32) -> FrameKind {
    event(
        &tid(2),
        AgentEvent::TerminalControl {
            lifecycle: ResourceLifecycle::Exited,
            exit_status: Some(status),
            input_holder: None,
            action: ControlAction::Exited,
            actor: None,
        },
    )
}

/// Success closes the overlay and kills its Terminal, silently.
#[test]
fn a_retained_floating_overlay_is_killed_when_its_process_succeeds() {
    let mut h = floating_parked();
    h.send(spawned(tid(2)));
    let outcome = h.send(exited(0));
    assert_eq!(outcome.kill_orphans, vec![tid(2)]);
    assert!(outcome.layout_replaced);
    assert!(h.mirror.expected_closes.contains(&tid(2)));
    assert!(!h.mirror.panes.contains_key(&tid(2)));
}

/// A failure stays up, read-only, titled with the exit, until a key.
#[test]
fn a_failed_floating_overlay_holds_its_screen() {
    let mut h = floating_parked();
    h.send(spawned(tid(2)));
    let outcome = h.send(exited(1));
    assert!(outcome.kill_orphans.is_empty() && outcome.layout_replaced);
    let slot = &h.mirror.panes[&tid(2)];
    assert_eq!(
        slot.floating.as_deref(),
        Some("Agent Board · exited 1 · any key")
    );
    assert!(slot.exited.is_some());
}

/// A command that ends at once exits before the reply that names its
/// terminal: the overlay still holds a failure, and closes on success.
#[test]
fn an_exit_that_outruns_the_spawn_reply_still_ends_the_overlay() {
    let mut h = floating_parked();
    h.send(exited(7));
    let outcome = h.send(spawned(tid(2)));
    assert!(outcome.kill_orphans.is_empty() && outcome.layout_replaced);
    let slot = &h.mirror.panes[&tid(2)];
    assert_eq!(
        slot.floating.as_deref(),
        Some("Agent Board · exited 7 · any key")
    );
    assert!(slot.exited.is_some(), "a key dismisses it");

    let mut h = floating_parked();
    h.send(exited(0));
    let outcome = h.send(spawned(tid(2)));
    assert_eq!(outcome.kill_orphans, vec![tid(2)]);
    assert!(!h.mirror.panes.contains_key(&tid(2)));
}

/// Every order of `items`.
fn orders<T: Clone>(items: &[T]) -> Vec<Vec<T>> {
    if items.is_empty() {
        return vec![Vec::new()];
    }
    let mut all = Vec::new();
    for (at, first) in items.iter().enumerate() {
        let mut rest = items.to_vec();
        rest.remove(at);
        for mut tail in orders(&rest) {
            tail.insert(0, first.clone());
            all.push(tail);
        }
    }
    all
}

/// The reply, the first screen (which seeds a plain slot when it leads), and
/// the exit, in every order: a failure is held and a success leaves nothing.
#[test]
fn an_overlay_ends_in_every_order_of_its_reply_screen_and_exit() {
    for status in [7, 0] {
        let screen = |h: &mut H| {
            h.send(begin_frame(&tid(2)));
            h.send(chunk_frame(&tid(2), b"failed"));
            h.send(ready_frame(&tid(2)))
        };
        for order in orders(&["reply", "screen", "exit"]) {
            let mut h = floating_parked();
            let mut killed = Vec::new();
            for step in &order {
                let outcome = match *step {
                    "reply" => h.send(spawned(tid(2))),
                    "screen" => screen(&mut h),
                    _ => h.send(exited(status)),
                };
                killed.extend(outcome.kill_orphans);
            }
            let floating = crate::attach::floating::floating_pane(&h.mirror.panes);
            if status == 0 {
                assert_eq!(floating, None, "{order:?}");
                assert_eq!(killed, vec![tid(2)], "{order:?}");
            } else {
                assert_eq!(floating, Some(&tid(2)), "{order:?}");
                let slot = &h.mirror.panes[&tid(2)];
                assert_eq!(
                    slot.floating.as_deref(),
                    Some("Agent Board · exited 7 · any key"),
                    "{order:?}"
                );
                assert!(killed.is_empty(), "{order:?}");
            }
            assert!(h.mirror.early_exits.is_empty(), "{order:?}");
        }
    }
}

/// With the terminal closed as well there is no screen to hold: no order
/// leaves a box that nothing will end, and a failure the box never showed is
/// said in the bar.
#[test]
fn an_overlay_whose_terminal_closes_leaves_no_box_in_any_order() {
    let closed = || FrameKind::ResourceClosed {
        terminal_id: tid(2),
        exit_status: Some(7),
        reason: phux_protocol::wire::frame::CloseReason::Exited,
        signal: None,
    };
    for order in orders(&["reply", "exit", "close"]) {
        let mut h = floating_parked();
        let mut said = Vec::new();
        for step in &order {
            let outcome = match *step {
                "reply" => h.send(spawned(tid(2))),
                "exit" => h.send(exited(7)),
                _ => h.send(closed()),
            };
            if *step == "reply" {
                said = outcome.notices;
            }
        }
        assert_eq!(
            crate::attach::floating::floating_pane(&h.mirror.panes),
            None,
            "{order:?}"
        );
        let unseen = order.iter().position(|step| *step == "close")
            < order.iter().position(|step| *step == "reply");
        assert_eq!(said.len(), usize::from(unseen), "{order:?}");
        assert!(h.mirror.early_exits.is_empty(), "{order:?}");
    }
}

/// Two overlays asked for at once: the first reply keeps what is known of the
/// second's terminal.
#[test]
fn one_overlays_reply_keeps_the_early_exit_of_another() {
    let mut h = floating_parked();
    h.mirror.pending_floating.insert(10, "other".to_owned());
    h.send(exited(7));
    h.send(FrameKind::ResourceSpawned {
        request_id: 10,
        result: SpawnResult::Err(phux_protocol::wire::frame::SpawnError::SpawnFailed(
            "no".to_owned(),
        )),
    });
    h.send(spawned(tid(2)));
    assert!(h.mirror.panes[&tid(2)].exited.is_some());
}
