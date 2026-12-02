//! The sheets page: every modal sheet in the one Sheet's frame.

use super::fixture::{Locale, Look};
use super::{DESKTOP, PHONE, Page, paint, settle, window, window_on};
use crate::desk::Desk;

/// Every sheet over the window, in the one Sheet's frame: Machines, What's
/// new, the chief's composer, the permissions sheet over onboarding's
/// Agents step and a raw recipe's review, on the desktop in both house
/// looks; Machines and What's new also in the phone's bottom form. Each
/// paints as `sheet-NAME-LOOK` (`sheet-NAME-phone` on the phone).
#[test]
fn the_gallery_paints_every_sheet() {
    let gpu = rune::render::Gpu::headless();
    let sheets: [Page; 5] = [
        ("machines", Desk::toggle_machines),
        ("news", Desk::toggle_news),
        ("chief", |d| {
            d.file.chief = Some("staff".into());
            d.open_chief();
        }),
        ("grant", |d| {
            d.onboarding.open = true;
            d.onboarding.step = crate::onboarding::Step::Agents;
            d.onboarding.grant_sheet = true;
        }),
        ("raw-relaunch", |d| {
            d.raw_relaunch.document = Some(
                "{\"operation\":\"exact\",\"recipe\":{\"argv\":[\"claude\",\"--resume\"]}}".into(),
            );
        }),
    ];
    for look in [Look::HouseDark, Look::HouseLight] {
        for (name, open) in sheets {
            let mut rt = window(DESKTOP, look.dark(), look.theme(), Locale::En);
            settle(&mut rt);
            rt.update(|d, _| open(d));
            settle(&mut rt);
            let scrim = format!("{}-scrim", sheet_key(name));
            assert!(rt.find(&scrim).is_some(), "{name}: {scrim} missing");
            paint(
                &gpu,
                &mut rt,
                DESKTOP,
                &format!("sheet-{name}-{}", look.tag()),
            );
        }
    }
    for (name, open) in &sheets[..2] {
        let mut rt = window_on(PHONE, true, None, Locale::En, true);
        settle(&mut rt);
        rt.update(|d, _| open(d));
        settle(&mut rt);
        paint(&gpu, &mut rt, PHONE, &format!("sheet-{name}-phone"));
    }
}

/// The key a gallery sheet's panel goes by.
fn sheet_key(name: &str) -> &str {
    match name {
        "raw-relaunch" => "raw-relaunch-review",
        name => name,
    }
}
