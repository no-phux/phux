//! Unread native capture/activation replies own actual engine retains.

use super::retire_cancelled;
use crate::actor::{
    NativeBootstrapReply, NativeBootstrapRequest, NativePublicationReply, NativePublicationRequest,
    TerminalActor,
};
use crate::native_state::{NativeStateError, OpaqueHistoryCursor};
use phux_protocol::ids::{BootstrapId, StreamId};
use tokio::sync::oneshot;

type BootstrapReply = Result<NativeBootstrapReply, NativeStateError>;

/// A full-budget bootstrap of terminal 1 for `owner` on `stream`.
fn bootstrap(
    owner: u64,
    stream: u64,
    generation: u64,
    reply: oneshot::Sender<BootstrapReply>,
) -> NativeBootstrapRequest {
    NativeBootstrapRequest::full_budget(
        owner,
        phux_protocol::ids::ResourceId::local(1),
        StreamId::new(stream).unwrap(),
        BootstrapId::new(generation).unwrap(),
        phux_protocol::caps::BootstrapLimits::default(),
        reply,
    )
}

/// Step queued captures until none is pending, within a bounded fixture.
fn drain_captures(actor: &mut TerminalActor) {
    for _ in 0..64 {
        if !actor.native_bootstrap_pending() {
            return;
        }
        actor.cooperative_native_step();
    }
    panic!("native capture exceeded its bounded cooperative fixture");
}

fn request(actor: &mut TerminalActor, generation: u64) -> oneshot::Receiver<BootstrapReply> {
    let (reply, response) = oneshot::channel();
    actor.handle_native_bootstrap(bootstrap(1, 7, generation, reply));
    drain_captures(actor);
    response
}

/// Owner 1's activation of `capture` as bootstrap `generation` on stream 7.
fn publication(
    generation: u64,
    capture: &NativeBootstrapReply,
    reply: oneshot::Sender<Result<NativePublicationReply, NativeStateError>>,
) -> NativePublicationRequest {
    NativePublicationRequest {
        owner: 1,
        terminal_id: phux_protocol::ids::ResourceId::local(1),
        stream_id: StreamId::new(7).unwrap(),
        bootstrap_id: BootstrapId::new(generation).unwrap(),
        cursor: capture.capture.cursor,
        cancellation: capture.capture.cancellation(),
        reply,
    }
}

fn engine_holds(actor: &TerminalActor, cursor: &OpaqueHistoryCursor) -> bool {
    actor
        .terminal
        .borrow_mut()
        .native_manager()
        .unwrap()
        .has_generation(cursor)
}

fn assert_released(actor: &TerminalActor, cursor: &OpaqueHistoryCursor) {
    assert!(!engine_holds(actor, cursor));
    assert!(actor.publication.native_cursor_owners.is_empty());
    assert!(actor.publication.native_publications.is_empty());
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn dropping_an_unread_successful_capture_releases_the_engine_without_a_detach() {
    let mut actor = TerminalActor::new(20, 5).unwrap().actor;
    let response = request(&mut actor, 1);
    let cursor = actor
        .publication
        .native_cursor_owners
        .values()
        .next()
        .unwrap()
        .cursor;
    assert!(engine_holds(&actor, &cursor));
    drop(response);
    retire_cancelled(&mut actor).await;
    assert_released(&actor, &cursor);
    assert!(
        request(&mut actor, 2).try_recv().unwrap().is_ok(),
        "the terminal can capture again"
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn dropping_an_unread_activation_success_releases_history_and_publication() {
    let mut actor = TerminalActor::new(20, 5).unwrap().actor;
    let capture = request(&mut actor, 1).try_recv().unwrap().unwrap();
    let cursor = capture.capture.cursor;
    let (reply, response) = oneshot::channel();
    actor.handle_native_publication(publication(1, &capture, reply));
    // Both replies succeeded. Their receivers disappearing is still withdrawal,
    // not a published subscription and not authority to retire any replacement.
    drop(capture);
    drop(response);
    retire_cancelled(&mut actor).await;
    assert_released(&actor, &cursor);
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn an_old_reply_drop_cannot_withdraw_a_same_cursor_replacement() {
    let mut actor = TerminalActor::new(20, 5).unwrap().actor;
    let old = request(&mut actor, 1).try_recv().unwrap().unwrap();
    let replacement = request(&mut actor, 2).try_recv().unwrap().unwrap();
    // An unchanged engine can reuse its opaque cursor, but not its lifetime.
    drop(old);
    retire_cancelled(&mut actor).await;
    let binding = actor
        .publication
        .native_cursor_owners
        .values()
        .next()
        .unwrap();
    assert_eq!(binding.bootstrap_id, BootstrapId::new(2).unwrap());
    assert!(!binding.cancellation.is_cancelled());
    let (reply, mut response) = oneshot::channel();
    actor.handle_native_publication(publication(2, &replacement, reply));
    let published = response.try_recv().unwrap().unwrap();
    let cursor = replacement.capture.cursor;
    drop(replacement);
    drop(published);
    retire_cancelled(&mut actor).await;
    assert_released(&actor, &cursor);
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn capture_capacity_refuses_before_queueing_and_recovers_after_reply_cancellation() {
    let mut actor = TerminalActor::new(20, 5).unwrap().actor;
    let mut responses = Vec::new();
    for owner in 1..=8 {
        let (reply, response) = oneshot::channel();
        actor.handle_native_bootstrap(bootstrap(owner, owner, 1, reply));
        responses.push(response);
    }
    let (reply, mut refused) = oneshot::channel();
    actor.handle_native_bootstrap(bootstrap(9, 9, 1, reply));
    assert!(matches!(
        refused.try_recv(),
        Ok(Err(NativeStateError::Saturated))
    ));
    drain_captures(&mut actor);
    let captures: Vec<_> = responses
        .iter_mut()
        .map(|response| response.try_recv().unwrap().unwrap())
        .collect();
    let cursor = captures[0].capture.cursor;
    assert!(engine_holds(&actor, &cursor));
    drop(captures);
    retire_cancelled(&mut actor).await;
    assert_released(&actor, &cursor);
    assert!(request(&mut actor, 2).try_recv().unwrap().is_ok());
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn cancelled_queued_activation_cannot_withdraw_its_published_successor() {
    let mut actor = TerminalActor::new(20, 5).unwrap().actor;
    let capture = request(&mut actor, 1).try_recv().unwrap().unwrap();
    let cursor = capture.capture.cursor;
    let (old_reply, old_response) = oneshot::channel();
    // Both requests captured the same lifetime before either entered the actor.
    let queued = publication(1, &capture, old_reply);
    let (reply, mut response) = oneshot::channel();
    actor.handle_native_publication(publication(1, &capture, reply));
    let publication = response.try_recv().unwrap().unwrap();
    drop(old_response);
    actor.handle_native_publication(queued);
    retire_cancelled(&mut actor).await;
    assert!(engine_holds(&actor, &cursor));
    assert!(
        !actor
            .publication
            .native_cursor_owners
            .values()
            .next()
            .unwrap()
            .cancellation
            .is_cancelled()
    );
    // The unread stale request had no authority over this newer reply owner.
    drop(publication);
    retire_cancelled(&mut actor).await;
    assert_released(&actor, &cursor);
}

/// A full pane of idle history cursors does not lock a ninth viewer out for
/// the whole TTL: its capture expires the cursor idle longest (phux-a6wjr).
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_full_pane_of_idle_cursors_makes_room_for_a_ninth_viewer()
-> Result<(), Box<dyn std::error::Error>> {
    let mut actor = TerminalActor::new(20, 5)?.actor;
    let mut held = Vec::new();
    for owner in 1..=8 {
        let (reply, response) = oneshot::channel();
        actor.handle_native_bootstrap(bootstrap(owner, owner, 1, reply));
        drain_captures(&mut actor);
        held.push(response);
        tokio::time::advance(std::time::Duration::from_millis(100)).await;
    }
    let held = held
        .iter_mut()
        .map(|response| Ok(response.try_recv()??))
        .collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()?;
    assert_eq!(actor.publication.native_cursor_owners.len(), 8);

    // Freshly issued cursors keep their slots.
    let (reply, mut refused) = oneshot::channel();
    actor.handle_native_bootstrap(bootstrap(9, 9, 1, reply));
    assert!(matches!(
        refused.try_recv(),
        Ok(Err(NativeStateError::Saturated))
    ));

    tokio::time::advance(std::time::Duration::from_secs(3)).await;
    let (reply, mut admitted) = oneshot::channel();
    actor.handle_native_bootstrap(bootstrap(9, 9, 2, reply));
    drain_captures(&mut actor);
    assert!(admitted.try_recv()?.is_ok());
    let owners: Vec<u64> = actor
        .publication
        .native_cursor_owners
        .keys()
        .map(|key| key.owner)
        .collect();
    assert_eq!(owners.len(), 8);
    assert!(
        !owners.contains(&1),
        "the oldest idle cursor gave up its slot"
    );
    assert!(owners.contains(&9));
    drop(held);
    Ok(())
}

/// A pane that a client has seen once keeps its native state for good, so a
/// theme that comes after that must still reach the program.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn default_colors_reach_a_terminal_that_was_captured() {
    use phux_protocol::caps::{TerminalColor, TerminalDefaultColors};

    let mut actor = TerminalActor::new(20, 5).unwrap().actor;
    let (_pty_output, mut pty_input) = actor.install_test_pty_channels();
    let _capture = request(&mut actor, 1);
    let (reply, done) = oneshot::channel();
    let foreground = TerminalColor { r: 1, g: 2, b: 3 };
    let background = TerminalColor {
        r: 0xfb,
        g: 0xfc,
        b: 0xfd,
    };
    actor.install_client_default_colors(phux_terminal_api::actor::SetDefaultColorsRequest {
        colors: TerminalDefaultColors {
            foreground,
            background,
        },
        reply,
    });
    done.await.expect("acknowledged");
    actor.terminal.borrow_mut().vt_write(b"\x1b]11;?\x1b\\");
    assert_eq!(
        pty_input.try_recv().expect("OSC 11 reply").bytes.as_ref(),
        b"\x1b]11;rgb:fbfb/fcfc/fdfd\x1b\\"
    );

    // A program that follows the theme hears of the next one, and only once.
    actor
        .terminal
        .borrow_mut()
        .vt_write(b"\x1b[?2031h\x1b[?996n");
    assert_eq!(
        pty_input.try_recv().expect("scheme reply").bytes.as_ref(),
        b"\x1b[?997;2n"
    );
    for _ in 0..2 {
        let (reply, _done) = oneshot::channel();
        actor.install_client_default_colors(phux_terminal_api::actor::SetDefaultColorsRequest {
            colors: TerminalDefaultColors {
                foreground: background,
                background: foreground,
            },
            reply,
        });
    }
    assert_eq!(
        pty_input.try_recv().expect("scheme report").bytes.as_ref(),
        b"\x1b[?997;1n"
    );
    assert!(pty_input.try_recv().is_err(), "the same colours again");
}
