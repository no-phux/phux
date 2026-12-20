//! The permissions sheet in each state a pass leaves it in, and the ways in.

use rune::accesskit::Action;
use rune::{Key, Runtime};

use super::super::tests::{has, snap, window};
use super::*;
use crate::desk::surfaces::Surface;
use crate::keys::Shortcut;
use crate::onboarding::{Grant, Pass};
use crate::test_support::drive::settle;

const APP: &str =
    "/Users/you/Library/Application Support/sh.phux/Server/Versions/Current/phux Server.app";
const BARE: &str = "/opt/homebrew/bin/phux";

/// A state of the sheet worth looking at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::ui) enum Shown {
    /// Nothing pressed yet: one granted, two to go.
    Idle,
    /// Mid-pass: one granted, the next one's pane open.
    Pass,
    /// Mid-pass, and the one granted isn't in the panes yet.
    PassApply,
    /// The server runs from a bare file, which is what gets dragged.
    Bare,
    /// All granted since the server started: a restart applies it.
    Apply,
    /// All granted and in the panes.
    Done,
}

impl Shown {
    pub(in crate::ui) const ALL: [(Self, &str); 6] = [
        (Self::Idle, "idle"),
        (Self::Pass, "pass"),
        (Self::PassApply, "pass-apply"),
        (Self::Bare, "bare"),
        (Self::Apply, "apply"),
        (Self::Done, "done"),
    ];
}

/// Put the sheet up in `shown`, as the CLI's answers would leave it.
pub(in crate::ui) fn show(d: &mut Desk, shown: Shown) {
    let granted = match shown {
        Shown::Idle | Shown::Pass | Shown::PassApply | Shown::Bare => 1,
        Shown::Apply | Shown::Done => 3,
    };
    let target = if shown == Shown::Bare { BARE } else { APP };
    let started = if matches!(shown, Shown::Apply | Shown::PassApply) {
        Grant::Denied
    } else {
        Grant::Granted
    };
    let services = Service::ALL.iter().enumerate().map(|(at, service)| {
        let grant = if at < granted {
            Grant::Granted
        } else {
            Grant::Denied
        };
        (*service, grant)
    });
    let ob = &mut d.onboarding;
    ob.permissions = Probe::Ready(Permissions {
        executable: Some(BARE.to_owned()),
        responsible_path: Some(target.to_owned()),
        bundle: None,
        services: services.collect(),
        at_start: Service::ALL.map(|s| (s, started)).to_vec(),
    });
    ob.bundle = Some(target.into());
    ob.pass = matches!(shown, Shown::Pass | Shown::PassApply).then_some(Pass {
        only: None,
        settled: true,
        open: Some(Service::ScreenRecording),
    });
    ob.grant_sheet = true;
}

/// The Agents step with the sheet over it in `shown`.
fn sheet(shown: Shown) -> Runtime<Desk> {
    let mut rt = window(Step::Agents);
    rt.update(|d, _| show(d, shown));
    settle(&mut rt);
    rt
}

fn says(rt: &Runtime<Desk>, words: &str) -> bool {
    rt.accessibility_json().to_string().contains(words)
}

/// One frame per runtime: a snapshot takes the glyph atlas's uploads.
pub(in crate::ui::onboarding) fn frames() {
    let mut rt = sheet(Shown::Idle);
    assert!(!has(&rt, "grant-full_disk_access"), "granted shows Granted");
    assert!(has(&rt, "grant-screen_recording") && has(&rt, "grant-accessibility"));
    assert!(has(&rt, "grant-all"), "one press for the rest");
    assert!(has(&rt, "grant-drag"), "the server's app to drag in");
    assert!(says(&rt, "1 of 3 granted"));
    assert!(!has(&rt, "grant-apply"));
    let badge = rt.state.badge_image().cloned();
    assert!(
        badge.is_some_and(|b| b.wait().is_ok()),
        "the pinned app icon decodes"
    );
    settle(&mut rt);
    snap(&mut rt, "3b-grant-sheet");

    let mut rt = sheet(Shown::Pass);
    assert!(!has(&rt, "grant-all"), "already under way");
    assert!(says(&rt, "turn on Screen Recording in System Settings"));
    assert!(says(&rt, "Open again"));
    assert!(!has(&rt, "grant-apply"), "nothing waits on a restart");
    snap(&mut rt, "3c-grant-pass");

    pass_apply_frames();

    let mut rt = sheet(Shown::Bare);
    assert!(says(&rt, "this exact file") && says(&rt, BARE));
    assert!(says(&rt, "phux, drag into the list"), "its real name");
    snap(&mut rt, "3d-grant-bare");

    let mut rt = sheet(Shown::Apply);
    assert!(has(&rt, "grant-apply") && has(&rt, "grant-restart"));
    assert!(says(&rt, "Restart to apply") && says(&rt, "running programs are interrupted"));
    assert!(!has(&rt, "grant-all"));
    snap(&mut rt, "3e-grant-apply");

    let mut rt = sheet(Shown::Done);
    assert!(says(&rt, "All granted") && !says(&rt, "Restart"));
    assert!(!has(&rt, "grant-apply") && !has(&rt, "grant-all"));
    snap(&mut rt, "3f-grant-done");

    let mut rt = window(Step::Agents);
    rt.update(|d, _| {
        show(d, Shown::Apply);
        d.close_grant_sheet();
    });
    settle(&mut rt);
    assert!(says(&rt, "All granted · restart to apply") && has(&rt, "onboarding-grant"));
    snap(&mut rt, "3g-agents-apply");

    let mut rt = over_panes();
    snap(&mut rt, "3h-permissions-over-panes");
}

/// A restart owed mid-pass: in the sheet, and on the card behind it.
fn pass_apply_frames() {
    let mut rt = sheet(Shown::PassApply);
    assert!(has(&rt, "grant-restart"), "a pass never hides the restart");
    assert!(says(&rt, "turn on Screen Recording") && says(&rt, "Restart to apply"));
    assert!(rt.accessibility_action("grant-restart", Action::Click, None));
    settle(&mut rt);
    assert_eq!(rt.state.onboarding.pass, None, "which ends the pass");
    assert_eq!(rt.state.onboarding.busy, Some(Busy::Restarting));
    let mut rt = sheet(Shown::PassApply);
    snap(&mut rt, "3c2-grant-pass-apply");

    // One granted and not in the panes: the card says so, and its button
    // opens the sheet with the restart in it, starting no pass.
    let mut rt = window(Step::Agents);
    rt.update(|d, _| {
        show(d, Shown::PassApply);
        d.close_grant_sheet();
    });
    settle(&mut rt);
    assert!(says(&rt, "1 of 3 granted · restart to apply"));
    snap(&mut rt, "3g2-agents-apply-partial");
    assert!(rt.accessibility_action("onboarding-grant", Action::Click, None));
    settle(&mut rt);
    assert_eq!(rt.state.onboarding.pass, None, "no pane opens over it");
    assert!(has(&rt, "grant-restart") && has(&rt, "grant-all"));
}

/// Manage Permissions, with onboarding long done.
fn over_panes() -> Runtime<Desk> {
    let mut rt = window(Step::Agents);
    rt.update(|d, tx| {
        d.skip_onboarding();
        d.shortcut(Shortcut::ManagePermissions, tx);
        show(d, Shown::Idle);
    });
    settle(&mut rt);
    rt
}

#[test]
fn only_a_bare_file_is_explained_as_one() {
    if !PERMISSIONS {
        return;
    }
    for (shown, bare) in [(Shown::Idle, false), (Shown::Bare, true)] {
        let rt = sheet(shown);
        assert_eq!(says(&rt, "this exact file"), bare, "{shown:?}");
        assert_eq!(says(&rt, "phux installer"), bare, "{shown:?}");
        assert_eq!(says(&rt, "phux Server, drag into the list"), !bare);
    }
}

#[test]
fn manage_permissions_opens_the_sheet_without_onboarding() {
    if !PERMISSIONS {
        // The fixture's `show` opens the sheet itself; here only the command runs.
        let mut rt = window(Step::Agents);
        rt.update(|d, tx| {
            d.skip_onboarding();
            d.shortcut(Shortcut::ManagePermissions, tx);
        });
        assert!(!rt.state.onboarding.grant_sheet, "no such panes here");
        return;
    }
    let mut rt = over_panes();
    assert!(has(&rt, "grant") && has(&rt, "grant-all"));
    assert!(!rt.state.onboarding.open);
    for step in ["onboarding", "onboarding-agents", "onboarding-continue"] {
        assert!(!has(&rt, step), "{step}");
    }
    assert_eq!(rt.state.surfaces().next_back(), Some(Surface::Grant));
    assert!(rt.state.modal().is_some(), "it has the keyboard");
    assert_eq!(rt.state.onboarding.pass, None, "nothing opens by itself");
    rt.key(crate::keys::plain(Key::Escape));
    settle(&mut rt);
    assert!(!has(&rt, "grant") && rt.state.modal().is_none());
}

#[test]
fn the_cards_button_starts_the_pass() {
    if !PERMISSIONS {
        return;
    }
    let mut rt = window(Step::Agents);
    assert!(rt.accessibility_action("onboarding-grant", Action::Click, None));
    settle(&mut rt);
    assert!(has(&rt, "grant"));
    let pass = rt.state.onboarding.pass;
    assert_eq!(
        pass.and_then(|p| p.open),
        Some(Service::ScreenRecording),
        "the first one missing, with no second press"
    );
    assert_eq!(pass.and_then(|p| p.only), None);
}
