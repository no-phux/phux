//! Faults the server had, each reproduced by name.
//!
//! A test for one that is still there states the right behavior and is marked
//! `#[should_panic]`, so it fails the moment the fault is fixed. Then delete
//! the attribute, and take the fault out of `known` in `model/random.rs`, so
//! the random run starts enforcing it.

use phux_core::{Org, ResourceKey};

use super::model::Model;
use super::model::oracle::Intent;
use super::*;
use crate::policy::{ConnectionGrant, Request, enforce};

type Outcome = Result<(), String>;

/// Run `body` over a fresh model with time paused, so held closes expire on
/// demand.
fn with_model(body: impl AsyncFnOnce(&mut Model) -> Option<()>) -> Outcome {
    let mut done = None;
    run(async {
        tokio::time::pause();
        done = body(&mut Model::new()).await;
    });
    done.ok_or_else(|| "the fixture is missing something it named".to_owned())
}

#[track_caller]
fn no_fault(model: &Model, before: &Org, intent: &Intent) {
    let broken = model.broken(before, intent);
    assert!(broken.is_empty(), "broke {broken:?}");
}

fn exists(model: &Model, pane: ResourceKey) -> bool {
    model.now().resource(&pane).is_some()
}

/// `KILL_RESOURCES` naming every pane of a persistent session needs only
/// `signal`, so it leaves the session; `SESSION_DELETE` needs `terminate`.
#[test]
fn killing_every_pane_with_signal_keeps_a_persistent_session() {
    let outcome = with_model(async |model| {
        let session = model.session("one")?;
        let panes = model.members("one");
        let wire = ow::session_key(session)?;
        let scopes = [format!("signal@session:{wire}")];
        let scopes = phux_protocol::scope::TerminalScopeSet::parse_all(&scopes).ok()?;
        let grant = ConnectionGrant::scoped(scopes, None).ok()?;
        let kill = Command::KillResources {
            ids: panes.iter().filter_map(|p| model.wire(*p)).collect(),
            operation_id: None,
        };
        let delete = Command::SessionDelete {
            operation: op(9),
            session: wire,
        };
        let admits = |command: &Command| {
            model
                .state
                .with(|s| enforce(s, CLIENT, &grant, Request::Command(command)).is_ok())
        };
        assert!(admits(&kill), "signal admits the kill");
        assert!(!admits(&delete), "signal does not admit the delete");

        let before = model.now();
        model.kill(&panes).await;
        no_fault(model, &before, &Intent::default());
        Some(())
    });
    assert_eq!(outcome, Ok(()));
}

/// A closed pane someone placed again during its grace keeps that one place
/// when an undo arrives.
#[test]
fn undoing_a_close_keeps_the_place_a_pane_was_given_since() {
    let outcome = with_model(async |model| {
        let session = model.session("one")?;
        let (first, second) = (*model.members("one").first()?, model.terminal(session)?);
        model.show(session, &[vec![vec![first]], vec![vec![second]]], false)?;
        model.hold(&[second], false);
        model.show(session, &[vec![vec![first], vec![second]]], false)?;

        let before = model.now();
        model.reopen(None);
        let intent = Intent {
            rewrites: true,
            ..Intent::default()
        };
        no_fault(model, &before, &intent);
        Some(())
    });
    assert_eq!(outcome, Ok(()));
}

/// The same pane, left alone, outlives the first close's grace.
#[test]
fn placing_a_closed_pane_again_cancels_its_close() {
    let outcome = with_model(async |model| {
        let session = model.session("one")?;
        let pane = *model.members("one").first()?;
        model.hold(&[pane], false);
        model.show(session, &[vec![vec![pane]]], false)?;
        model.expire().await;
        assert!(exists(model, pane), "placing it again cancels the close");
        Some(())
    });
    assert_eq!(outcome, Ok(()));
}

/// So does one moved to another session.
#[test]
fn moving_a_closed_pane_cancels_its_close() {
    let outcome = with_model(async |model| {
        let (pane, two) = (*model.members("one").first()?, model.session("two")?);
        model.hold(&[pane], false);
        model.move_to(&[pane], two)?;
        model.expire().await;
        assert!(exists(model, pane), "moving it cancels the close");
        Some(())
    });
    assert_eq!(outcome, Ok(()));
}

/// Moving a pane out of a closed session keeps the pane, and with it the
/// throwaway session it now holds open. The closed session still ends, though
/// nothing it was closed with is left in it.
#[test]
fn a_closed_session_ends_without_a_pane_that_moved_out() {
    let outcome = with_model(async |model| {
        let (pane, two) = (*model.members("one").first()?, model.session("two")?);
        for gone in model.members("two") {
            model.exit(gone);
        }
        model.state.with_mut(|s| {
            let owner = phux_core::Actor::owner();
            s.set_session_keep_empty("one", true, &owner);
        });
        assert_eq!(model.hold(&[pane], true), CommandResult::Ok);
        model.move_to(&[pane], two)?;
        model.state.with_mut(|s| {
            let owner = phux_core::Actor::owner();
            s.set_session_keep_empty("two", false, &owner);
        });
        model.expire().await;
        assert!(exists(model, pane), "moving it takes it out of the close");
        assert!(
            model.session("two").is_some(),
            "nor does its new session end"
        );
        assert!(model.session("one").is_none(), "the closed session ends");
        Some(())
    });
    assert_eq!(outcome, Ok(()));
}

/// So does one whose panes all exited during the grace.
#[test]
fn a_closed_session_ends_when_its_panes_already_exited() {
    let outcome = with_model(async |model| {
        let panes = model.members("one");
        assert_eq!(model.hold(&panes, true), CommandResult::Ok);
        for pane in panes {
            model.exit(pane);
        }
        assert!(
            model.session("one").is_some(),
            "a saved session outlives them"
        );
        model.expire().await;
        assert!(model.session("one").is_none(), "the closed session ends");
        Some(())
    });
    assert_eq!(outcome, Ok(()));
}

/// Closing a session with a locked tab ends it with the grace, as
/// `SESSION_KILL` does at once.
#[test]
fn closing_a_session_with_a_locked_tab_ends_it() {
    let outcome = with_model(async |model| {
        let session = model.session("one")?;
        let panes = model.members("one");
        model.show(session, &[vec![panes.clone()]], false)?;
        model.lock(session, [1; 16], true)?;
        assert_eq!(model.hold(&panes, true), CommandResult::Ok);
        model.expire().await;
        assert!(
            model.session("one").is_none(),
            "the session ends with its grace"
        );
        Some(())
    });
    assert_eq!(outcome, Ok(()));
}

/// Undoing a session close leaves an earlier pane close what it was. Its pane
/// is kept when it is placed again, and the session outlives it when not.
#[test]
fn undoing_a_session_close_leaves_an_earlier_pane_close_as_it_was() {
    for back in [true, false] {
        let outcome = with_model(async |model| {
            let session = model.session("one")?;
            let (first, second) = (*model.members("one").first()?, model.terminal(session)?);
            model.show(session, &[vec![vec![first]], vec![vec![second]]], false)?;
            model.hold(&[second], false);
            model.hold(&[first, second], true);
            model.reopen(None);
            if back {
                model.show(session, &[vec![vec![first]], vec![vec![second]]], false)?;
            } else {
                model.exit(first);
            }
            model.expire().await;
            assert_eq!(exists(model, second), back, "only a pane put back stays");
            assert!(model.session("one").is_some(), "nothing ends the session");
            Some(())
        });
        assert_eq!(outcome, Ok(()));
    }
}

/// A store that refuses the write when the wait ends delays the close; it
/// does not drop it. Undo still works until then.
#[test]
fn a_held_session_ends_once_its_store_takes_the_write() {
    for undone in [false, true] {
        let outcome = with_model(async |model| {
            let store = crate::org_store::MemOrgStore::default();
            let fail = store.fail_commits();
            model.state.with_mut(|s| s.set_org_store(Box::new(store)));
            model.hold(&model.members("one"), true);
            fail.store(true, std::sync::atomic::Ordering::Relaxed);
            model.expire().await;
            assert!(model.session("one").is_some(), "the store refused");
            fail.store(false, std::sync::atomic::Ordering::Relaxed);
            if undone {
                assert!(matches!(model.reopen(None), CommandResult::OkWith(_)));
            }
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
            assert_eq!(model.session("one").is_some(), undone);
            Some(())
        });
        assert_eq!(outcome, Ok(()));
    }
}

/// A store that keeps refusing is given a few minutes. Then the session stays
/// for good, whatever the store does later, and a client in it is told once.
#[test]
fn a_close_the_store_keeps_refusing_is_given_up_and_said() {
    let outcome = with_model(async |model| {
        let (tx, mut mailbox) = tokio::sync::mpsc::channel(8);
        let store = crate::org_store::MemOrgStore::default();
        let fail = store.fail_commits();
        let attached = model.state.with_mut(|s| {
            s.set_org_store(Box::new(store));
            let caps = phux_protocol::caps::ClientCapabilities::default();
            let limits = phux_protocol::caps::BootstrapLimits::default();
            let profile = phux_protocol::caps::BootstrapProfile::SynthesizedVtRaw;
            s.attach(ClientId(7), "one", tx, caps, profile, limits)
        });
        assert!(attached.is_ok());
        model.hold(&model.members("one"), true);
        fail.store(true, std::sync::atomic::Ordering::Relaxed);
        tokio::time::sleep(std::time::Duration::from_secs(120)).await;
        assert!(mailbox.try_recv().is_err(), "still trying");
        tokio::time::sleep(std::time::Duration::from_secs(120)).await;
        fail.store(false, std::sync::atomic::Ordering::Relaxed);
        tokio::time::sleep(std::time::Duration::from_secs(600)).await;
        assert!(model.session("one").is_some(), "the session stays");
        let said = mailbox.try_recv().ok()?;
        let crate::state::Outbound::Frame(phux_protocol::wire::frame::FrameKind::Error {
            message,
            ..
        }) = said
        else {
            return None;
        };
        assert!(
            message.starts_with("session 'one' is still open"),
            "{message}"
        );
        assert!(mailbox.try_recv().is_err(), "said once");
        Some(())
    });
    assert_eq!(outcome, Ok(()));
}

/// What is bound to a stopping pane goes with it, so a layout may leave only
/// that pane in a locked tab. The block model must follow; a difference ends
/// the test's process.
#[test]
fn a_locked_tab_may_be_left_only_its_stopping_pane() {
    let done = |result: &CommandResult| assert!(!refused(result), "{result:?}");
    let outcome = with_model(async |model| {
        let session = model.session("one")?;
        let pane = *model.members("one").first()?;
        model.child(pane)?;
        let bound = *model.members("one").iter().find(|key| **key != pane)?;
        done(&model.terminate(pane)?);
        done(&model.show(session, &[vec![vec![pane], vec![bound]]], false)?);
        let tab = model.layout(session).first()?.id;
        model.lock(session, tab, true)?;
        assert!(model.layout(session).first()?.locked);
        done(&model.show(session, &[vec![vec![pane]]], false)?);
        assert!(model.layout(session).first()?.locked);
        Some(())
    });
    assert_eq!(outcome, Ok(()));
}

fn refused(result: &CommandResult) -> bool {
    matches!(
        result,
        CommandResult::Refused(_) | CommandResult::Error { .. }
    )
}
