//! The permissions pass: one press, then only what System Settings reports.
//! The offline fixture has no CLI, so every command it "runs" fails at once
//! and the answers here are sent by hand.

use std::path::Path;

use rune::Tx;
use rune::prefs::Prefs;

use super::super::{Busy, Desk, Done, Probe};
use super::desk;
use crate::onboarding::{Grant, Permissions, Service, Step};

const BARE: &str = "/opt/homebrew/bin/phux";
const INSTALLED: &str = "/S/Versions/Current/phux Server.app";

/// The first `granted` services granted since the server started, the
/// server running from the bare file.
fn perms(granted: usize) -> Permissions {
    let services = Service::ALL.iter().enumerate().map(|(at, service)| {
        let grant = if at < granted {
            Grant::Granted
        } else {
            Grant::Denied
        };
        (*service, grant)
    });
    Permissions {
        executable: Some(BARE.to_owned()),
        responsible_path: Some(BARE.to_owned()),
        bundle: None,
        services: services.collect(),
        at_start: Service::ALL.map(|s| (s, Grant::Denied)).to_vec(),
    }
}

fn answer(d: &mut Desk, tx: &mut Tx, perms: Permissions) {
    let _ = d.onboarding.done.sender.send(Done::Permissions(Ok(perms)));
    d.pump_onboarding(tx);
}

/// The window on the Agents step, knowing `first`, nothing pressed yet.
fn on_agents(first: Permissions, run: impl FnOnce(&mut Desk, &mut Tx)) {
    let mut rt = crate::test_support::runtime(
        desk(Prefs::memory()),
        crate::ui::view,
        (1100.0, 720.0),
        rune::Env::new(true, 2.0),
    );
    rt.update(|d, tx| {
        d.open_onboarding();
        d.go_to(Step::Agents);
        d.pump_onboarding(tx);
        answer(d, tx, first);
        assert_eq!(d.onboarding.pass, None, "nothing opens until Grant");
        run(d, tx);
    });
}

fn open(d: &Desk) -> Option<Service> {
    d.onboarding.pass.and_then(|pass| pass.open)
}

#[test]
fn one_press_goes_through_every_permission() {
    on_agents(perms(0), |d, tx| {
        d.grant_all();
        assert!(d.onboarding.grant_sheet, "the sheet comes with it");
        let mut opened = vec![open(d)];
        for granted in [0, 1, 1, 2] {
            answer(d, tx, perms(granted));
            opened.push(open(d));
        }
        assert_eq!(
            opened,
            [
                Some(Service::FullDiskAccess),
                Some(Service::FullDiskAccess),
                Some(Service::ScreenRecording),
                Some(Service::ScreenRecording),
                Some(Service::Accessibility),
            ],
            "each grant opens the next pane, with no press in between"
        );
        answer(d, tx, perms(3));
        assert_eq!(d.onboarding.pass, None, "the last one ends the pass");
        assert!(d.onboarding.grant_sheet, "and leaves the sheet to read");
        assert_eq!(d.onboarding.busy, None, "panes may be busy: no restart");
    });
}

#[test]
fn a_rows_button_grants_that_one_only_and_closing_ends_a_pass() {
    on_agents(perms(0), |d, tx| {
        d.grant(Service::Accessibility);
        assert_eq!(open(d), Some(Service::Accessibility));
        let mut one = perms(0);
        one.services[2].1 = Grant::Granted;
        answer(d, tx, one);
        assert_eq!(d.onboarding.pass, None, "it doesn't go on to the others");

        d.grant_all();
        assert_eq!(open(d), Some(Service::FullDiskAccess));
        d.close_grant_sheet();
        d.pump_onboarding(tx);
        assert_eq!(d.onboarding.pass, None);
        answer(d, tx, perms(1));
        assert_eq!(d.onboarding.pass, None, "a closed sheet opens no pane");
    });
}

#[test]
fn the_program_to_drag_stays_the_same_through_a_pass() {
    on_agents(perms(0), |d, tx| {
        assert_eq!(d.onboarding.bundle.as_deref(), Some(Path::new(BARE)));
        d.grant_all();
        // `--open` names another path, and so does a later answer.
        let _ = (d.onboarding.done.sender).send(Done::Opened(Ok(Some(INSTALLED.to_owned()))));
        let mut other = perms(1);
        other.responsible_path = Some("/Applications/Other.app".to_owned());
        answer(d, tx, other.clone());
        assert_eq!(open(d), Some(Service::ScreenRecording));
        assert_eq!(
            d.onboarding.bundle.as_deref(),
            Some(Path::new(BARE)),
            "never another program mid-pass"
        );
        d.close_grant_sheet();
        answer(d, tx, other);
        assert_eq!(
            d.onboarding.bundle.as_deref(),
            Some(Path::new("/Applications/Other.app")),
            "between passes it follows the server"
        );
    });
}

#[test]
fn a_server_outside_the_installed_app_is_moved_in_first() {
    let outside = || Permissions {
        bundle: Some(INSTALLED.to_owned()),
        ..perms(0)
    };
    on_agents(outside(), |d, tx| {
        d.grant_all();
        assert_eq!(d.onboarding.busy, Some(Busy::Moving));
        assert_eq!(open(d), None, "no pane before the move");
        // The fixture's `phux upgrade` fails at once; the pass asks again.
        d.pump_onboarding(tx);
        assert_eq!(d.onboarding.busy, None);
        let inside = "/S/Versions/v1/phux Server.app";
        answer(
            d,
            tx,
            Permissions {
                executable: Some(format!("{inside}/Contents/MacOS/phux")),
                responsible_path: Some(inside.to_owned()),
                ..outside()
            },
        );
        assert_eq!(open(d), Some(Service::FullDiskAccess));
        assert_eq!(d.onboarding.bundle.as_deref(), Some(Path::new(INSTALLED)));
    });
    // Still outside after the move: on with the file it runs from.
    on_agents(outside(), |d, tx| {
        d.grant_all();
        d.pump_onboarding(tx);
        answer(d, tx, outside());
        assert_eq!(d.onboarding.busy, None, "one move, never a second");
        assert_eq!(open(d), Some(Service::FullDiskAccess));
        assert_eq!(d.onboarding.bundle.as_deref(), Some(Path::new(BARE)));
    });
    // Nothing installed: nothing to move into.
    on_agents(perms(0), |d, _| {
        d.grant_all();
        assert_eq!(d.onboarding.busy, None);
        assert_eq!(open(d), Some(Service::FullDiskAccess));
    });
}

#[test]
fn a_restart_applies_what_was_granted_and_a_failed_poll_keeps_the_answer() {
    on_agents(perms(3), |d, tx| {
        let needs =
            |d: &Desk| (d.onboarding.permissions.ready()).is_some_and(Permissions::needs_apply);
        assert!(needs(d));
        d.restart_server();
        assert_eq!(d.onboarding.busy, Some(Busy::Restarting));
        d.restart_server();
        // The fixture's restart fails at once, and so does the ask after
        // it: the last real answer stays on screen.
        d.pump_onboarding(tx);
        assert_eq!(d.onboarding.busy, None);
        assert!(matches!(d.onboarding.permissions, Probe::Ready(_)));
        let live = Permissions {
            at_start: Service::ALL.map(|s| (s, Grant::Granted)).to_vec(),
            ..perms(3)
        };
        answer(d, tx, live);
        assert!(!needs(d), "the new server started with them");
    });
}

#[test]
fn the_move_is_tried_once_for_a_server_however_many_passes() {
    let outside = || Permissions {
        bundle: Some(INSTALLED.to_owned()),
        ..perms(0)
    };
    on_agents(outside(), |d, tx| {
        d.open_grant_sheet();
        d.grant(Service::FullDiskAccess);
        assert_eq!(d.onboarding.busy, Some(Busy::Moving));
        d.pump_onboarding(tx);
        answer(d, tx, outside());
        assert_eq!(open(d), Some(Service::FullDiskAccess));
        // That pass ends; each later one goes straight to its pane.
        answer(
            d,
            tx,
            Permissions {
                bundle: Some(INSTALLED.to_owned()),
                ..perms(1)
            },
        );
        assert_eq!(d.onboarding.pass, None);
        d.grant(Service::ScreenRecording);
        assert_eq!(d.onboarding.busy, None, "it couldn't move then either");
        assert_eq!(open(d), Some(Service::ScreenRecording));
        d.close_grant_sheet();
        d.grant_all();
        assert_eq!(d.onboarding.busy, None);
        d.close_grant_sheet();
        // Another server file: that one may be able to move.
        let other = Permissions {
            executable: Some("/usr/local/bin/phux".to_owned()),
            ..outside()
        };
        answer(d, tx, other);
        d.grant_all();
        assert_eq!(d.onboarding.busy, Some(Busy::Moving));
    });
}

#[test]
fn restart_pressed_during_a_pass_ends_it() {
    on_agents(perms(0), |d, tx| {
        d.grant_all();
        answer(d, tx, perms(1));
        assert_eq!(open(d), Some(Service::ScreenRecording));
        d.restart_server();
        assert_eq!(d.onboarding.pass, None);
        assert_eq!(d.onboarding.busy, Some(Busy::Restarting));
        assert!(d.onboarding.grant_sheet, "the sheet stays to read");
        // Back from the restart, nothing opens by itself.
        d.pump_onboarding(tx);
        answer(d, tx, perms(1));
        assert_eq!(d.onboarding.pass, None);
    });
}

#[test]
fn a_restart_that_outran_its_wait_never_says_sessions_were_untouched() {
    let late = super::super::grant::restart_error(
        "`phux server restart --json` did not finish in 180 s; your sessions were not changed."
            .to_owned(),
    );
    assert!(!late.contains("not changed") && late.contains("restart"));
    assert_eq!(super::super::grant::restart_error("no".to_owned()), "no");
    assert!(super::super::grant::RESTART > super::super::SLOW);
}
