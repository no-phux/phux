//! Server updates that would leave this app behind.

use super::*;

/// A server that moves to a protocol this app can't speak would leave the
/// window with nothing it can open. Until the app can move too, the server
/// stays, and the card says who waits for whom.
#[test]
fn a_server_only_update_across_a_major_is_held_until_the_app_can_follow() {
    let own = updates::own_protocol();
    let next = "99.0";
    let mut updater = updater();
    updater.cli = Some(cli(&own));
    assert_eq!(
        updater.action(),
        Some(Action::UpdateServer { retry: false })
    );
    assert_eq!(updater.server_waits(), None);

    updater.cli = Some(cli(next));
    assert_eq!(updater.action(), None);
    let waits = updater.server_waits().unwrap_or_default();
    assert!(waits.contains("2.0.0") && waits.contains("app"), "{waits}");
    // Not by another way in either, nor by finishing one begun elsewhere.
    updater.upgrade_server();
    assert_eq!(updater.work, Work::Idle);
    assert_eq!(updater.message.as_deref(), Some(waits.as_str()));
    updater.pending_handoff = true;
    updater.cli.as_mut().unwrap().protocol_current = Some(next.to_owned());
    assert_eq!(updater.action(), None);
    updater.pending_handoff = false;

    // An app update that doesn't cross goes alone.
    updater.release = Some(release(&own));
    assert_eq!(updater.action(), Some(Action::Download));
    // One that does takes the server along, and only then.
    updater.release = Some(release(next));
    assert_eq!(updater.server_waits(), None);
    assert_eq!(updater.action(), Some(Action::DownloadForBoth));
    updater.staged = Some("99.0.0".to_owned());
    assert_eq!(updater.action(), Some(Action::RestartAndUpdateServer));
    // A phux too old to say what it would speak is not held back.
    updater.staged = None;
    updater.release = None;
    updater.cli.as_mut().unwrap().protocol_target = None;
    assert_eq!(
        updater.action(),
        Some(Action::UpdateServer { retry: false })
    );
}

/// The phux on disk can be past this app before the server is: a package
/// manager put it there, or a hand-over was refused. What was last checked may
/// be old or missing, so the phux itself is asked right before it is handed the
/// server, and it is handed nothing when this app could not follow.
#[test]
fn a_server_is_never_handed_to_a_phux_this_app_cannot_follow() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let phux = dir.path().join("phux");
    let ran = dir.path().join("phux.ran");
    std::fs::write(
        &phux,
        "#!/bin/sh\ncase \"$*\" in\n\
         runtime-info*) echo '{\"protocol\":{\"major\":99,\"minor\":0,\"patch\":0}}' ;;\n\
         *--check*) echo '{\"schema_version\":2,\"current_version\":\"1.0.0\",\"target_version\":\"99.0.0\",\"update_available\":true,\"install\":{\"mutable\":true},\"protocol\":{\"current\":\"1.0\",\"target\":\"99.0\"}}' ;;\n\
         *) echo \"$*\" >> \"$0.ran\"; echo '{\"schema_version\":2,\"server_handoff\":{\"result\":\"upgrading\"}}' ;;\nesac\n",
    )
    .unwrap();
    std::fs::set_permissions(&phux, std::fs::Permissions::from_mode(0o755)).unwrap();
    let own = updates::own_protocol();
    // Never checked; nothing due; package managed; due, by a check from before
    // the release that crosses; begun and refused earlier.
    let cases = [
        (None, false),
        (Some((false, true)), false),
        (Some((true, false)), false),
        (Some((true, true)), false),
        (Some((false, true)), true),
    ];
    for (known, pending) in cases {
        let mut updater = updater();
        updater.target = Some((phux.clone(), "/isolated/socket".into()));
        updater.pending_handoff = pending;
        updater.cli = known.map(|(available, mutable)| Cli {
            available,
            mutable,
            protocol_current: Some(own.clone()),
            ..cli(&own)
        });
        updater.upgrade_server();
        let done = updater.done.receiver.recv_timeout(Duration::from_secs(10));
        assert!(!ran.exists(), "{known:?} {pending}: it was handed over");
        let Ok(Done::Held(leads, install)) = done else {
            panic!("{known:?} {pending}: not held");
        };
        updater.held(leads, install);
        let message = updater.message.clone().unwrap_or_default();
        assert!(message.contains("needs a newer app"), "{message}");
        assert_eq!(updater.work, Work::Idle);
        // Known now, so the next click needs no worker.
        updater.message = None;
        updater.upgrade_server();
        if updater.cli.is_some() {
            assert_eq!(updater.work, Work::Idle, "{known:?} {pending}");
        }
    }
}
