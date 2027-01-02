use super::*;
use crate::commands::doctor::Status;

/// Server-reported disabled listeners fail with a restart hint when the
/// store now loads.
#[test]
fn server_reported_disabled_listeners_fail_with_a_restart_hint_when_the_store_is_fine() {
    use phux_protocol::wire::{
        ListenerDisabledReason, RemoteListenerSlot, RemoteListenerTransport, RemoteListenersReport,
    };

    let report = RemoteListenersReport::new().with_listeners(vec![
        RemoteListenerSlot::disabled(
            RemoteListenerTransport::Wss,
            Some("100.64.0.2:8787".into()),
            ListenerDisabledReason::TokenStoreLoadFailed,
        ),
        RemoteListenerSlot::disabled(
            RemoteListenerTransport::Quic,
            Some("100.64.0.2:8788".into()),
            ListenerDisabledReason::TokenStoreLoadFailed,
        ),
    ]);

    let check = remote_listeners_check(Some(&report), true);
    assert_eq!(check.status, Status::Fail);
    assert!(
        check.detail.contains("wss") && check.detail.contains("quic"),
        "detail must name every disabled transport: {}",
        check.detail
    );
    let hint = check.hint.expect("hint");
    assert!(
        hint.contains("loads now") && (hint.contains("restart") || hint.contains("upgrade")),
        "a healthy store against a disabled server must say restart: {hint}"
    );

    let bound = RemoteListenersReport::new().with_listeners(vec![RemoteListenerSlot::bound(
        RemoteListenerTransport::Wss,
        "127.0.0.1:8787",
    )]);
    assert_eq!(
        remote_listeners_check(Some(&bound), true).status,
        Status::Pass
    );
    assert_eq!(remote_listeners_check(None, true).status, Status::Pass);
}

/// A listener a resumed server left unbound for its policy names the
/// mode as the remedy, not a bind error.
#[test]
fn a_policy_refused_listener_names_the_mode() {
    use phux_protocol::wire::{
        ListenerDisabledReason, RemoteListenerSlot, RemoteListenerTransport, RemoteListenersReport,
    };

    let report = RemoteListenersReport::new().with_listeners(vec![RemoteListenerSlot::disabled(
        RemoteListenerTransport::Quic,
        Some("0.0.0.0:8788".into()),
        ListenerDisabledReason::PolicyModeRefused,
    )]);
    let check = remote_listeners_check(Some(&report), true);
    assert_eq!(check.status, Status::Fail);
    assert!(
        check.detail.contains("policy_mode_refused"),
        "{}",
        check.detail
    );
    let hint = check.hint.expect("hint");
    assert!(
        hint.contains("mode = \"paired\"") && hint.contains("phux upgrade"),
        "{hint}"
    );
}

/// A listener still retrying its bind warns with the bind error and says
/// no restart is needed; one that gave up beside it still fails.
#[test]
fn a_listener_waiting_to_bind_warns_with_the_reason() {
    use phux_protocol::wire::{
        ListenerDisabledReason, RemoteListenerSlot, RemoteListenerTransport, RemoteListenersReport,
    };

    let waiting = RemoteListenerSlot::waiting(
        RemoteListenerTransport::Quic,
        "100.94.129.125:8788",
        "Cannot assign requested address (os error 99)",
    );
    let report = RemoteListenersReport::new().with_listeners(vec![waiting.clone()]);
    let check = remote_listeners_check(Some(&report), true);
    assert_eq!(check.status, Status::Warn);
    assert!(
        check.detail.contains(
            "quic at 100.94.129.125:8788 waiting to bind (Cannot assign requested address"
        ),
        "{}",
        check.detail
    );
    assert!(check.hint.expect("hint").contains("no restart"));

    let mixed = RemoteListenersReport::new().with_listeners(vec![
        waiting,
        RemoteListenerSlot::disabled(
            RemoteListenerTransport::Wss,
            Some("100.94.129.125:8787".into()),
            ListenerDisabledReason::TlsSetupFailed,
        ),
    ]);
    assert_eq!(
        remote_listeners_check(Some(&mixed), true).status,
        Status::Fail
    );
}

/// A dead socket may still be called stale. A live incompatible server fails
/// with the stop-and-start recovery and is not told to remove the socket.
#[test]
fn an_incompatible_remote_probe_is_not_told_to_remove_the_socket() {
    use phux_client::attach::AttachError;

    let dead = AttachError::Io(std::io::Error::from(std::io::ErrorKind::ConnectionRefused));
    let dead_check = remote_probe_failure(std::path::Path::new("/tmp/dead.sock"), &dead, None);
    assert_eq!(dead_check.status, Status::Warn);
    let dead_hint = dead_check.hint.expect("hint");
    assert!(dead_hint.contains("stale"), "{dead_hint}");
    assert!(
        dead_hint.contains("remove it and start a fresh server"),
        "{dead_hint}"
    );

    let err = AttachError::IncompatibleProtocol(
        "incompatible protocol: client offered 1.4.0, server requires 0.9.x; \
         update the phux server so protocol major.minor match"
            .to_owned(),
    );
    let check = remote_probe_failure(std::path::Path::new("/tmp/old.sock"), &err, Some(4242));
    assert_eq!(check.status, Status::Fail);
    let text = format!("{}\n{}", check.detail, check.hint.expect("hint"));
    assert!(text.contains("is older than this phux"), "{text}");
    assert!(!text.contains("kill"), "{text}");
    assert!(
        !text.contains("stale") && !text.contains("remove"),
        "{text}"
    );

    let other = AttachError::Io(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
    let other_check = remote_probe_failure(std::path::Path::new("/tmp/denied.sock"), &other, None);
    assert_eq!(other_check.status, Status::Warn);
    let other_hint = other_check.hint.expect("hint");
    assert!(!other_hint.contains("stale"), "{other_hint}");
    assert!(!other_hint.contains("remove"), "{other_hint}");
}

/// An overlay listener waiting for its address warns, names no bogus
/// address, and says no restart is needed (#2430).
#[test]
fn a_listener_waiting_for_its_address_warns() {
    use phux_protocol::wire::{RemoteListenerSlot, RemoteListenerTransport, RemoteListenersReport};

    let report = RemoteListenersReport::new().with_listeners(vec![
        RemoteListenerSlot::bound(RemoteListenerTransport::Quic, "100.94.129.125:8788"),
        RemoteListenerSlot::waiting_for_address(RemoteListenerTransport::Wss),
    ]);
    let check = remote_listeners_check(Some(&report), true);
    assert_eq!(check.status, Status::Warn);
    assert_eq!(
        check.detail,
        "remote surface down: wss waiting for a private network address"
    );
    assert!(check.hint.expect("hint").contains("no restart"));
}

/// A bound, healthy listener whose replies cannot leave the host is its own
/// finding: the listener check still passes, and the remedy is the host's
/// return route, not pairing or a restart. Without a failed reply there is
/// no finding.
#[test]
fn failed_replies_on_a_healthy_listener_are_a_distinct_finding() {
    use phux_protocol::wire::{RemoteListenerSlot, RemoteListenerTransport, RemoteListenersReport};
    let mut quic = RemoteListenerSlot::bound(RemoteListenerTransport::Quic, "0.0.0.0:8788");
    let healthy = RemoteListenersReport::new().with_listeners(vec![quic.clone()]);
    assert!(remote_replies_check(&healthy).is_none());

    quic.reply_failure = Some(
        "12 sends failed, the last to 100.124.2.116:51234 3s ago: No route to host (os error 65)"
            .to_owned(),
    );
    let routeless = RemoteListenersReport::new().with_listeners(vec![quic]);
    assert_eq!(
        remote_listeners_check(Some(&routeless), true).status,
        Status::Pass,
        "the listener itself is healthy"
    );
    let check = remote_replies_check(&routeless).expect("a finding");
    assert_eq!(check.name, "remote-replies");
    assert_eq!(check.status, Status::Warn);
    assert!(
        check.detail.contains("No route to host") && check.detail.contains("100.124.2.116"),
        "{}",
        check.detail
    );
    let hint = check.hint.expect("hint");
    assert!(
        hint.contains("route") && hint.contains("No re-pair"),
        "{hint}"
    );
}
