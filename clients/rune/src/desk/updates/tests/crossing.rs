//! Server updates that would leave this app behind.

use super::*;

impl Updater {
    /// An update of the managed phux that leads to `protocol`.
    pub(crate) fn hold_for_test(&mut self, protocol: &str) {
        self.target = Some(("/phux".into(), "/sock".into()));
        self.manage_phux = true;
        self.cli = Some(cli(protocol));
    }

    /// Open the card as "Check for updates" does, without a check.
    pub(crate) fn ask_for_test(&mut self) {
        self.asked = true;
    }
}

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

/// Once 2.0 is out the app's feed offers a 2.0 app, while a phux that has to
/// take the last 1.x release first is offered that. The app that is running can
/// open it, so it is offered now, by itself, and not hidden behind the new app.
#[test]
fn a_server_update_this_app_can_follow_goes_first_beside_a_newer_app() {
    let own = updates::own_protocol();
    let mut updater = updater();
    updater.cli = Some(cli(&own));
    updater.release = Some(release("99.0"));
    let alone = Some(Action::UpdateServer { retry: false });
    assert_eq!(updater.server_waits(), None);
    assert_eq!(updater.action(), alone);
    assert_eq!(
        updater.protocol_warning(),
        None,
        "the app is not updated now"
    );
    // Downloaded already, the newer app still waits its turn.
    updater.staged = Some("99.0.0".to_owned());
    assert_eq!(updater.server_waits(), None);
    assert_eq!(updater.action(), alone);
    // A refused hand-over is finished the same way.
    updater.pending_handoff = true;
    updater.cli.as_mut().unwrap().protocol_current = Some(own);
    assert_eq!(updater.action(), Some(Action::UpdateServer { retry: true }));

    // Then the app waits until this computer's server can come along.
    updater.pending_handoff = false;
    updater.staged = None;
    updater.cli.as_mut().unwrap().available = false;
    assert_eq!(updater.action(), None);
    updater.cli = Some(cli("99.0"));
    assert_eq!(updater.action(), Some(Action::DownloadForBoth));
}

/// A newer app can't open the servers this one is using, so it is not offered
/// while one of them has yet to move. The card names them and what to run.
#[test]
fn an_app_that_would_leave_servers_behind_waits_for_them() {
    let others = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
    let mut updater = updater();
    updater.release = Some(release("99.0"));
    updater.cli = Some(Cli {
        available: false,
        ..cli(&updates::own_protocol())
    });
    assert_eq!(updater.action(), None);
    let waits = updater.app_waits().expect("it waits");
    assert!(waits.contains("this computer"), "{waits}");
    assert!(
        !waits.contains("First run"),
        "the app does that one: {waits}"
    );
    assert!(updater.card_open(), "the card says so without being asked");

    // This computer's phux comes along, and the other machine does not.
    updater.cli = Some(cli("99.0"));
    assert_eq!(updater.action(), Some(Action::DownloadForBoth));
    assert!(updater.note_others(others(&["mini"])));
    assert_eq!(updater.action(), None);
    let waits = updater.app_waits().expect("it waits");
    assert!(waits.contains("phux on mini, which is"), "{waits}");
    assert!(waits.contains("run `phux update` on mini."), "{waits}");
    // Downloaded before that was known, it waits just the same.
    updater.staged = Some("99.0.0".to_owned());
    assert_eq!(updater.action(), None);
    updater.staged = None;

    // A server nobody uses any more must not hold the app for ever.
    updater.note_others(others(&["attic", "mini"]));
    updater.go_on_anyway();
    assert_eq!(updater.app_waits(), None);
    assert_eq!(updater.action(), Some(Action::DownloadForBoth));
    // That was about this version. The next one asks again.
    updater.release.as_mut().unwrap().version = "99.1.0".to_owned();
    assert_eq!(updater.action(), None);

    // Once they moved on, or for an app of this major, nothing waits.
    updater.note_others(others(&[]));
    assert_eq!(updater.action(), Some(Action::DownloadForBoth));
    updater.note_others(others(&["mini"]));
    updater.release = Some(release(&updates::own_protocol()));
    updater.cli = None;
    assert_eq!(updater.action(), Some(Action::Download));
}

/// Going on past a server is possible even when its own update keeps failing,
/// and then the app goes without it.
#[test]
fn the_app_can_go_without_a_server_that_only_takes_its_own_update() {
    let mut updater = updater();
    updater.release = Some(release("99.0"));
    updater.cli = Some(cli(&updates::own_protocol()));
    let alone = Some(Action::UpdateServer { retry: false });
    assert_eq!(updater.action(), alone);
    updater.go_on_anyway();
    assert_eq!(updater.action(), Some(Action::Download));
    assert!(updater.protocol_warning().is_some(), "it still says so");
    assert_eq!(updater.server_waits(), None);
}

/// The list of other machines follows what the window really speaks to.
#[test]
fn a_machine_leaves_the_list_only_when_its_server_moved_on() {
    use phux_client_runtime::control::Status;
    let mut desk = crate::test_support::window();
    desk.machines.current = Some("mini".to_owned());
    desk.connection.status = Status::Attached;
    desk.note_other_servers();
    let listed = |desk: &Desk| desk.updater.others.iter().cloned().collect::<Vec<_>>();
    assert_eq!(listed(&desk), ["mini"]);
    let refusal = |words: &str| Err(format!("`phux ls` failed: {words}"));
    desk.machines
        .glances
        .insert(Some("box".to_owned()), Ok(Vec::new()));
    desk.note_other_servers();
    assert_eq!(listed(&desk), ["box", "mini"]);

    // Asleep or offline is not updated.
    desk.connection.status = Status::Connecting;
    desk.machines
        .glances
        .insert(Some("box".to_owned()), refusal("timed out"));
    desk.note_other_servers();
    assert_eq!(listed(&desk), ["box", "mini"]);

    let newer = "this phux is older than the server on /tmp/phux.sock";
    desk.machines
        .glances
        .insert(Some("box".to_owned()), refusal(newer));
    desk.link.incompatible = Some("client offered 1.4.0, server requires 2.x; no".to_owned());
    desk.note_other_servers();
    assert!(listed(&desk).is_empty());
}

/// The check has an address for 2.0 and for nothing else. An app must not show
/// it for its own major's updates, nor invent one for a later major.
#[test]
fn only_the_step_from_1_to_2_can_be_tried_first() {
    use super::super::crossing::crosses_to_2;
    assert!(crosses_to_2("1.4", "2.0"));
    for (own, offered) in [
        ("1.4", "1.5"),
        ("1.4", "3.0"),
        ("2.0", "2.1"),
        ("2.0", "3.0"),
    ] {
        assert!(!crosses_to_2(own, offered), "{own} to {offered}");
    }
}
