//! The native host's Liquid Glass controls: Rune lays them out and runs
//! their presses; `UIKit` draws them only where glass may draw and nothing
//! covers them. Desktop and opaque phones keep Rune's own controls.

use super::*;
use crate::desk::phone::navigation::Page;
use crate::num;
use serde_json::Value;

const TOP: [&str; 2] = ["phone-back", "phone-more"];

fn native() -> (std::sync::Arc<Client>, Runtime<Desk>) {
    let (client, mut rt) = fixture();
    rt.update(|d, tx| {
        d.native = Some(crate::mobile::Platform::test());
        tx.instant();
    });
    settle_ticks(&mut rt);
    (client, rt)
}

fn shown(rt: &Runtime<Desk>) -> Vec<Value> {
    crate::mobile::controls(rt)
        .as_array()
        .unwrap()
        .iter()
        .filter(|control| control["painted"] != true)
        .cloned()
        .collect()
}

fn ids(rt: &Runtime<Desk>) -> Vec<String> {
    shown(rt)
        .iter()
        .map(|c| c["id"].as_str().unwrap().to_owned())
        .collect()
}

fn control(rt: &Runtime<Desk>, id: &str) -> Value {
    shown(rt)
        .into_iter()
        .find(|c| c["id"] == id)
        .unwrap_or_else(|| panic!("no native {id}"))
}

fn element(rt: &Runtime<Desk>, key: &str) -> rune::ElementInfo {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("no element {key}"))
}

#[test]
fn the_top_bar_is_native_glass_at_rune_layout_with_no_rune_paint() {
    let (_client, rt) = native();
    let expected = TOP;
    assert_eq!(ids(&rt), expected);
    for id in expected {
        let c = control(&rt, id);
        let (rect, _) = rt.presented(id).unwrap();
        let exported: Vec<f32> = c["rect"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| num::narrow(v.as_f64().unwrap()))
            .collect();
        assert_eq!(exported, rect, "{id} sits exactly where Rune laid it out");
        assert!(
            rect[2] >= 44.0 && rect[3] >= 44.0,
            "{id} keeps its touch size"
        );
        assert!(c["symbol"].as_str().is_some_and(|s| !s.is_empty()));
        assert!(c["label"].as_str().is_some_and(|s| !s.is_empty()));
        assert_eq!(c["enabled"], true);
        // The placeholder is empty: Rune paints neither surface nor glyph
        // under the glass, which would otherwise blur through it.
        let info = element(&rt, id);
        assert_eq!(info.fill.a, 0.0, "{id} has no Rune surface");
        assert!(info.label.is_some(), "{id} keeps its accessibility name");
    }
    assert_eq!(control(&rt, "phone-back")["symbol"], "chevron.left");
    // Where you are is a plain navigation title Rune draws, not glass, and
    // its line names the computer; no pill row takes the terminal's.
    assert!(element(&rt, "phone-place").label.is_some());
    let machine = rt.state.machines.label().to_owned();
    let suffix = format!(" · {machine}");
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref().is_some_and(|t| t.ends_with(&suffix))),
        "the title's line names {machine}"
    );
    assert!(rt.find("phone-connection").is_none());
}

#[test]
fn desktop_phones_and_opaque_accessibility_settings_keep_rune_controls() {
    // The desktop-hosted phone has no native host.
    let (_client, mut rt) = fixture();
    settle_ticks(&mut rt);
    assert!(ids(&rt).is_empty());
    assert!(
        element(&rt, "phone-back").fill.a > 0.0,
        "Rune paints the opaque control"
    );

    let (_client, mut rt) = native();
    rt.update(|d, tx| {
        d.set_accessibility(true, "UICTContentSizeCategoryL");
        tx.instant();
    });
    settle_ticks(&mut rt);
    assert!(ids(&rt).is_empty(), "Reduce Transparency draws opaque");
    assert!(element(&rt, "phone-back").fill.a > 0.0);

    let (_client, mut rt) = native();
    rt.set_system_increased_contrast(true);
    settle_ticks(&mut rt);
    assert!(ids(&rt).is_empty(), "Increased Contrast draws opaque");
}

#[test]
fn a_native_tap_runs_the_controls_press_and_a_covering_page_hides_it() {
    let (_client, mut rt) = native();
    assert!(
        !crate::mobile::press(&mut rt, "phone-session-new"),
        "not shown this frame"
    );
    assert!(crate::mobile::press(&mut rt, "phone-back"));
    settle_ticks(&mut rt);
    assert_eq!(rt.state.phone_page(), Some(Page::Sessions));
    // The drawer slides in over the top bar: let it land.
    run_frames(&mut rt, 90);
    // The page covers the top bar: its glass would float over the page.
    let now = ids(&rt);
    assert!(!now.iter().any(|id| TOP.contains(&id.as_str())), "{now:?}");
    let dock = control(&rt, "phone-session-new");
    assert_eq!(dock["title"], "New session");
    assert_eq!(dock["label"], "New session");
    assert_eq!(dock["symbol"], "plus");
    assert_eq!(dock["enabled"], true);
    assert_eq!(dock["square"], false);
    assert_eq!(element(&rt, "phone-session-new").fill.a, 0.0);
    rt.update(|d, tx| {
        d.toggle_square_phone_corners();
        tx.instant();
    });
    settle_ticks(&mut rt);
    let square = control(&rt, "phone-session-new");
    assert_eq!(square["square"], true);
    assert_eq!(square["rect"], dock["rect"]);
    // Done is the page's glass checkmark, and closes it.
    let done = control(&rt, "phone-navigation-close");
    assert_eq!(done["label"], "Done");
    assert_eq!(done["symbol"], "checkmark");
    assert!(crate::mobile::press(&mut rt, "phone-navigation-close"));
    settle_ticks(&mut rt);
    assert_eq!(rt.state.phone_page(), None);
}

#[test]
fn more_carries_whats_new_unread_dot_natively() {
    let (_client, mut rt) = native();
    rt.update(|d, tx| {
        d.news.unread = false;
        tx.instant();
    });
    settle_ticks(&mut rt);
    assert_eq!(control(&rt, "phone-more")["label"], "Terminal actions");
    assert_eq!(control(&rt, "phone-more")["badge"], Value::Null);
    rt.update(|d, tx| {
        d.news.unread = true;
        tx.instant();
    });
    settle_ticks(&mut rt);
    let more = control(&rt, "phone-more");
    assert_eq!(more["label"], "Terminal actions, What's new has updates");
    assert_eq!(more["badge"].as_array().map(Vec::len), Some(3));
}

/// The system keyboard has its own Return; it never needs a duplicate.
#[test]
fn the_system_keyboard_owns_return_while_it_shows() {
    let (_client, mut rt) = native();
    for keyboard in [true, false] {
        rt.update(move |d, tx| {
            d.phone.as_mut().unwrap().keyboard = keyboard;
            tx.instant();
        });
        settle_ticks(&mut rt);
        assert_eq!(rt.find("phone-accessory").is_some(), keyboard);
        assert!(rt.find("phone-key-Enter").is_none());
    }
}

#[test]
fn a_toast_is_native_glass_that_opens_into_its_full_card_on_a_tap() {
    use crate::desk::NoticeKind;
    let (_client, mut rt) = native();
    rt.update(|d, tx| {
        d.say(
            NoticeKind::Error,
            "Couldn't reach the computer. Check it is awake.",
        );
        tx.instant();
    });
    settle_ticks(&mut rt);
    let words = control(&rt, "toast-glass");
    let notice = rt.state.toasts().front().unwrap().options.clone();
    assert_eq!(words["title"], notice.headline());
    assert_eq!(words["subtitle"], notice.text);
    assert_eq!(words["leading"], true);
    assert_eq!(
        words["badge"].as_array().map(Vec::len),
        Some(3),
        "an error's dot"
    );
    assert_eq!(control(&rt, "toast-close")["symbol"], "xmark");
    assert_eq!(
        element(&rt, "toast-glass").fill.a,
        0.0,
        "glass owns its words"
    );
    assert!(
        rt.find("toast-words").is_none(),
        "no Rune card under the glass"
    );

    // A tap opens the whole card, held, in Rune's paint; a tap on it lets go.
    assert!(crate::mobile::press(&mut rt, "toast-glass"));
    settle_ticks(&mut rt);
    assert!(rt.state.toasts().pinned());
    assert!(rt.find("toast-words").is_some());
    let now = ids(&rt);
    assert!(!now.iter().any(|id| id.starts_with("toast")), "{now:?}");
    rt.update(|d, _| d.pin_toasts());
    settle_ticks(&mut rt);
    assert!(rt.find("toast-glass").is_some());

    // The offer is its own glass capsule and runs the offer.
    rt.update(|d, tx| {
        d.clear_notices();
        d.settings.notifications = true;
        d.offer("Notifications are on.", "Turn off", |d| {
            d.settings.notifications = false;
        });
        tx.instant();
    });
    settle_ticks(&mut rt);
    assert_eq!(control(&rt, "toast-offer")["title"], "Turn off");
    assert!(crate::mobile::press(&mut rt, "toast-offer"));
    settle_ticks(&mut rt);
    assert!(!rt.state.settings.notifications);
}
