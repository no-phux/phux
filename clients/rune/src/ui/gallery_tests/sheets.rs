//! The sheets page: every modal sheet in the one Sheet's frame.

use super::fixture::{Locale, Look};
use super::{GALLERY, PHONE, Page, paint, settle, window, window_on};
use crate::desk::Desk;
use crate::ui::onboarding::{GrantShown, show_grant};

const SHEETS: [Page; 5] = [
    ("machines", Desk::toggle_machines),
    ("news", Desk::toggle_news),
    ("chief", |d| {
        d.file.chief = Some("staff".into());
        d.open_chief();
    }),
    ("grant", |d| {
        d.onboarding.open = true;
        d.onboarding.step = crate::onboarding::Step::Agents;
        show_grant(d, GrantShown::Idle);
    }),
    ("raw-relaunch", |d| {
        d.raw_relaunch.document = Some(
            "{\"operation\":\"exact\",\"recipe\":{\"argv\":[\"claude\",\"--resume\"]}}".into(),
        );
        d.raw_relaunch.summary = vec!["command: claude --resume".into(), "folder: ~/w5".into()];
    }),
];

#[test]
fn ui_cycle_sheets() {
    use crate::test_support::drive::{settle_animations, settle_ticks};
    assert_eq!(
        SHEETS.map(|(name, _)| name),
        ["machines", "news", "chief", "grant", "raw-relaunch"]
    );
    for (phone, size, sheets) in [(false, GALLERY, &SHEETS[..]), (true, PHONE, &SHEETS[..2])] {
        let mut rt = window_on(size, true, None, Locale::En, phone);
        for &(name, open) in sheets {
            rt.update(|d, tx| {
                d.onboarding.open = false;
                // Opening Machines normally refreshes ~/.ssh/config.
                if name == "machines" {
                    d.machines.open = true;
                } else {
                    open(d);
                }
                tx.instant();
            });
            settle_ticks(&mut rt);
            let panel = sheet_key(name);
            let scrim = format!("{panel}-scrim");
            assert!(rt.find(panel).is_some(), "{name}, phone={phone}");
            assert!(rt.find(&scrim).is_some(), "{scrim}, phone={phone}");
            rt.key(crate::keys::plain(rune::Key::Escape));
            settle_animations(&mut rt);
            assert!(rt.find(panel).is_none(), "{name}, phone={phone}");
            assert!(rt.find(&scrim).is_none(), "{scrim}, phone={phone}");
            assert_eq!(rt.state.onboarding.open, name == "grant");
            assert_eq!(rt.state.modal().is_some(), name == "grant");
        }
    }
}

/// Every sheet over the window, in both house looks; Machines and What's
/// new also in the phone's bottom form.
#[test]
fn gallery_sheets_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for look in [Look::HouseDark, Look::HouseLight] {
        for (name, open) in SHEETS {
            let mut rt = window(GALLERY, look.dark(), look.theme(), Locale::En);
            settle(&mut rt);
            rt.update(|d, _| open(d));
            settle(&mut rt);
            let scrim = format!("{}-scrim", sheet_key(name));
            assert!(rt.find(&scrim).is_some(), "{name}: {scrim} missing");
            paint(
                gpu,
                &mut rt,
                GALLERY,
                &format!("sheet-{name}-{}", look.tag()),
            );
        }
    }
    // The permissions sheet where a pass leaves it, and over the panes.
    for look in [Look::HouseDark, Look::HouseLight] {
        for (shown, name) in GrantShown::ALL {
            let mut rt = window(GALLERY, look.dark(), look.theme(), Locale::En);
            settle(&mut rt);
            rt.update(|d, _| {
                d.onboarding.open = shown != GrantShown::Idle;
                d.onboarding.step = crate::onboarding::Step::Agents;
                show_grant(d, shown);
            });
            settle(&mut rt);
            assert!(rt.find("grant-scrim").is_some(), "{name}");
            let name = format!("sheet-grant-{name}-{}", look.tag());
            paint(gpu, &mut rt, GALLERY, &name);
        }
    }
    for (name, open) in &SHEETS[..2] {
        let mut rt = window_on(PHONE, true, None, Locale::En, true);
        settle(&mut rt);
        rt.update(|d, _| open(d));
        settle(&mut rt);
        paint(gpu, &mut rt, PHONE, &format!("sheet-{name}-phone"));
    }
}

/// The key a gallery sheet's panel goes by.
fn sheet_key(name: &str) -> &str {
    match name {
        "raw-relaunch" => "raw-relaunch-review",
        name => name,
    }
}
