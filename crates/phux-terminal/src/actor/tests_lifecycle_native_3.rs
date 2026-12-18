use super::*;
use phux_protocol::ids::{BootstrapId, StreamId};
use phux_protocol::wire::frame::TombstoneReason;

const OWNER: u64 = 7;
const STREAM_A: StreamId = StreamId::new(1).expect("stream");
const STREAM_B: StreamId = StreamId::new(2).expect("stream");
const BOOT_A: BootstrapId = BootstrapId::new(1).expect("bootstrap");
const BOOT_B: BootstrapId = BootstrapId::new(2).expect("bootstrap");
const REPLACEMENT_A: BootstrapId = BootstrapId::new(3).expect("bootstrap");

fn drain_tombstones(
    output: &mut tokio::sync::broadcast::Receiver<ResourceOutput>,
) -> Vec<(StreamId, BootstrapId, TombstoneReason)> {
    let mut tombstones = Vec::new();
    while let Ok(message) = output.try_recv() {
        if let ResourceOutput::Control {
            frame:
                FrameKind::BootstrapTombstone {
                    stream_id,
                    bootstrap_id,
                    reason,
                    ..
                },
            ..
        } = message
        {
            tombstones.push((stream_id, bootstrap_id, reason));
        }
    }
    tombstones
}

#[tokio::test(flavor = "current_thread")]
async fn two_native_pumps_from_one_client_do_not_tombstone_each_other() {
    let bundle = TerminalActor::new(20, 5).expect("new actor");
    let mut actor = bundle.actor;
    let mut output = bundle.handle.output.subscribe();
    let first = capture_native_for_pump(&mut actor, OWNER, STREAM_A, BOOT_A);
    let second = capture_native_for_pump(&mut actor, OWNER, STREAM_B, BOOT_B);

    let tombstones = drain_tombstones(&mut output);
    assert!(
        tombstones.is_empty(),
        "a sibling pump must not tombstone the first: {tombstones:?}"
    );
    let bindings = &actor.publication.native_cursor_owners;
    assert!(
        bindings.contains_key(&NativeCursorKey::new(OWNER, STREAM_A))
            && bindings.contains_key(&NativeCursorKey::new(OWNER, STREAM_B)),
        "both pumps keep a live binding"
    );
    activate_native_for_pump(&mut actor, OWNER, STREAM_A, BOOT_A, first.capture.cursor)
        .expect("first pump still activates publication");
    activate_native_for_pump(&mut actor, OWNER, STREAM_B, BOOT_B, second.capture.cursor)
        .expect("second pump activates publication");

    actor.release_native_owner(OWNER);
    assert!(
        actor.publication.native_cursor_owners.is_empty(),
        "client detach still releases every pump for that owner"
    );
}

/// Recapturing one `(owner, stream_id)` tombstones only that binding.
#[tokio::test(flavor = "current_thread")]
async fn recapturing_the_same_owner_stream_tombstones_only_that_binding() {
    let bundle = TerminalActor::new(20, 5).expect("new actor");
    let mut actor = bundle.actor;
    let mut output = bundle.handle.output.subscribe();
    let first = capture_native_for_pump(&mut actor, OWNER, STREAM_A, BOOT_A);
    let sibling = capture_native_for_pump(&mut actor, OWNER, STREAM_B, BOOT_B);
    while output.try_recv().is_ok() {}

    let replacement = capture_native_for_pump(&mut actor, OWNER, STREAM_A, REPLACEMENT_A);
    assert_eq!(
        drain_tombstones(&mut output),
        [(STREAM_A, BOOT_A, TombstoneReason::ExplicitReattach)],
        "recapture tombstones only the same (owner, stream) generation"
    );
    let bound_bootstrap = |stream| {
        actor
            .publication
            .native_cursor_owners
            .get(&NativeCursorKey::new(OWNER, stream))
            .map(|binding| binding.bootstrap_id)
    };
    assert_eq!(bound_bootstrap(STREAM_A), Some(REPLACEMENT_A));
    assert_eq!(bound_bootstrap(STREAM_B), Some(BOOT_B));
    assert!(
        activate_native_for_pump(&mut actor, OWNER, STREAM_A, BOOT_A, first.capture.cursor)
            .is_err(),
        "the recaptured generation cannot activate publication"
    );
    activate_native_for_pump(&mut actor, OWNER, STREAM_B, BOOT_B, sibling.capture.cursor)
        .expect("sibling pump still activates");
    activate_native_for_pump(
        &mut actor,
        OWNER,
        STREAM_A,
        REPLACEMENT_A,
        replacement.capture.cursor,
    )
    .expect("replacement pump activates");
}

/// Two pumps of one client joining one capture both stay waiters and
/// activate publication.
#[tokio::test(flavor = "current_thread")]
async fn two_same_client_pumps_can_share_one_pending_capture() {
    let bundle = TerminalActor::new(20, 5).expect("new actor");
    let mut actor = bundle.actor;
    let mut response_a = begin_capture(&mut actor, OWNER, STREAM_A, BOOT_A);
    let mut response_b = begin_capture(&mut actor, OWNER, STREAM_B, BOOT_B);
    assert_eq!(
        actor
            .publication
            .pending_native_bootstrap
            .as_ref()
            .map(|pending| pending.waiters.len()),
        Some(2),
        "both pumps wait on the shared capture"
    );

    let mut first = None;
    let mut second = None;
    for _ in 0..64 {
        if first.is_none()
            && let Ok(result) = response_a.try_recv()
        {
            first = Some(result.expect("first capture"));
        }
        if second.is_none()
            && let Ok(result) = response_b.try_recv()
        {
            second = Some(result.expect("second capture"));
        }
        if first.is_some() && second.is_some() {
            break;
        }
        actor.cooperative_native_step();
    }
    let first = first.expect("first capture finished");
    let second = second.expect("second capture finished");
    assert_eq!(first.capture.cursor, second.capture.cursor);
    activate_native_for_pump(&mut actor, OWNER, STREAM_A, BOOT_A, first.capture.cursor)
        .expect("first shared waiter activates");
    activate_native_for_pump(&mut actor, OWNER, STREAM_B, BOOT_B, second.capture.cursor)
        .expect("second shared waiter activates");
}
