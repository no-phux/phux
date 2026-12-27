//! The native host's Liquid Glass controls: Rune lays them out and runs
//! their presses; `UIKit` draws them only where glass may draw and nothing
//! covers them. Desktop and opaque phones keep Rune's own controls.

use super::*;
use crate::desk::phone::navigation::Page;
use crate::num;
use crate::ui::element;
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
    assert_eq!(
        element(&rt, &format!("phone-place-title-{machine}"))
            .text
            .as_deref(),
        Some(machine.as_str()),
        "the untitled terminal names its computer above the connection state"
    );
    assert!(rt.find("phone-connection").is_none());
}

#[test]
fn angular_replaces_native_glass_across_theme_changes() {
    let (_client, mut rt) = native();
    let original = rt.state.settings.theme;
    rt.update(|d, _| d.choose_theme(crate::theme::find("cyber-terminal")));
    settle_ticks(&mut rt);
    assert_eq!(ids(&rt), TOP);
    rt.update(|d, _| d.choose_phone_style("angular"));
    settle_ticks(&mut rt);
    assert!(ids(&rt).is_empty());
    for key in TOP {
        let button = element(&rt, key);
        assert!(button.fill.a > 0.0 && button.label.is_some());
        assert!(button.rect[2] >= 44.0 && button.rect[3] >= 44.0);
    }
    rt.update(|d, _| d.choose_theme(original));
    settle_ticks(&mut rt);
    assert!(ids(&rt).is_empty());
    rt.update(|d, _| d.choose_phone_style("classic"));
    settle_ticks(&mut rt);
    assert_eq!(ids(&rt), TOP);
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
    let painted_dock = |rt: &Runtime<Desk>| {
        crate::mobile::controls(rt)
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == "phone-session-new" && c["painted"] == true)
            .expect("UIKit hosts the Rune-painted session action")
            .clone()
    };
    let dock = painted_dock(&rt);
    assert_eq!(dock["title"], "New session");
    assert_eq!(dock["label"], "New session");
    assert_eq!(dock["symbol"], "plus");
    assert_eq!(dock["enabled"], true);
    assert_eq!(dock["square"], false);
    assert!(element(&rt, "phone-session-dock").fill.a > 0.0);
    assert_eq!(element(&rt, "phone-session-new").fill.a, 0.0);
    rt.update(|d, tx| {
        d.toggle_square_phone_corners();
        tx.instant();
    });
    settle_ticks(&mut rt);
    let square = painted_dock(&rt);
    assert_eq!(square["square"], true);
    assert_eq!(square["rect"], dock["rect"]);
    // Every page's glass ✕ closes it.
    let close = control(&rt, "phone-navigation-close");
    assert_eq!(close["label"], "Close");
    assert_eq!(close["symbol"], "xmark");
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
    assert_eq!(control(&rt, "phone-more")["label"], "Pane actions");
    assert_eq!(control(&rt, "phone-more")["badge"], Value::Null);
    rt.update(|d, tx| {
        d.news.unread = true;
        tx.instant();
    });
    settle_ticks(&mut rt);
    let more = control(&rt, "phone-more");
    assert_eq!(more["label"], "Pane actions, What's new has updates");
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

/// A hardware keyboard's keys stand in for the key bar, whose rows go to
/// the terminal; detached, the bar comes back.
#[test]
fn a_hardware_keyboard_keeps_the_key_bar_down_and_the_rows_go_to_the_grid() {
    let (_client, mut rt) = native();
    rt.update(|d, tx| {
        d.phone.as_mut().unwrap().keyboard = true;
        tx.instant();
    });
    settle_ticks(&mut rt);
    assert!(rt.find("phone-accessory").is_some());
    let stage = |rt: &rune::Runtime<Desk>| rt.presented("phone-stage").unwrap().0[3];
    let with_bar = stage(&rt);
    crate::mobile::set_hardware_keyboard(&mut rt, true);
    settle_ticks(&mut rt);
    assert!(rt.find("phone-accessory").is_none());
    assert!(
        stage(&rt) > with_bar + 40.0,
        "{} after {with_bar}",
        stage(&rt)
    );
    // The system's own keyboard up anyway (a simulator typing with the
    // Mac's keys): its keys have no esc or arrows, so the bar stays.
    crate::mobile::keyboard(&mut rt, 300.0, 300.0);
    settle_ticks(&mut rt);
    assert!(rt.find("phone-accessory").is_some());
    crate::mobile::keyboard(&mut rt, 0.0, 0.0);
    crate::mobile::set_hardware_keyboard(&mut rt, false);
    settle_ticks(&mut rt);
    assert!(rt.find("phone-accessory").is_some());
}

/// A pointer's secondary click over the terminal offers Paste where it
/// landed; over the top bar it stays a touch. A sheet that covers the
/// terminal takes the menu away.
#[test]
fn a_secondary_click_offers_paste_only_over_the_terminal() {
    let (_client, mut rt) = native();
    settle_ticks(&mut rt);
    let [x, y, w, h] = rt.presented("phone-stage").unwrap().0;
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    assert!(crate::mobile::secondary_click(&mut rt, cx, cy));
    let requests = crate::mobile::take_requests(&mut rt);
    assert_eq!(requests["paste_menu"], serde_json::json!([cx, cy]));
    assert!(!crate::mobile::secondary_click(&mut rt, cx, y - 10.0));
    let requests = crate::mobile::take_requests(&mut rt);
    assert!(requests["paste_menu"].is_null());
    assert_eq!(requests["covered"], false);
    assert!(crate::mobile::open_link(&mut rt, "phux://inbox"));
    assert_eq!(crate::mobile::take_requests(&mut rt)["covered"], true);
}

/// A pane's palette row names its session; its `@` id is a command line's.
#[test]
fn a_phones_palette_shows_no_pane_ids() {
    let (client, mut rt) = native();
    let topology = client.topology().expect("panes");
    rt.update(|d, _| {
        d.connection.topology = Some(topology.clone());
        d.toggle_palette();
    });
    let list = rt.state.palette_hits();
    let panes: Vec<_> = (list.iter())
        .map(|hit| &hit.item)
        .filter(|item| item.kind == "terminal")
        .collect();
    assert!(!panes.is_empty());
    assert_eq!(panes.len(), topology.panes.len());
    for (item, pane) in panes.iter().zip(&topology.panes) {
        assert_eq!(item.detail, pane.session_name);
    }
}

/// The app can't post notifications, so Settings offers no switch that says
/// they are on, and says what shows instead.
#[test]
fn a_phone_that_cannot_notify_offers_no_switch() {
    let (_client, mut rt) = native();
    rt.update(|d, tx| {
        d.toggle_settings();
        d.settings_category(crate::desk::SettingsCategory::Notifications);
        tx.instant();
    });
    settle_ticks(&mut rt);
    assert!(rt.find("set-read-output").is_some(), "the page is open");
    assert!(rt.find("set-notifications").is_none());
    assert!(
        rt.find("phone-banners").is_some(),
        "it says banners are missing"
    );
    let words: Vec<_> = rt.elements().into_iter().filter_map(|e| e.text).collect();
    assert!(words.iter().any(|w| w == "Not yet"), "{words:?}");
    assert!(
        words.iter().any(|w| w.contains("Lock Screen")),
        "and what shows instead"
    );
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

/// Terminal settings show the terminal as they draw it, and the sample
/// follows each change: the line height, and the cursor's shape,
/// thickness and corners.
#[test]
fn terminal_settings_preview_the_line_height_and_cursor_live() {
    let (_client, mut rt) = native();
    rt.update(|d, tx| {
        d.toggle_settings();
        d.settings_category(crate::desk::SettingsCategory::Terminal);
        tx.instant();
    });
    settle_ticks(&mut rt);
    let tall = |rt: &Runtime<Desk>| element(rt, "settings-terminal-preview").rect[3];
    let before = (tall(&rt), element(&rt, "sample-cursor").rect);
    rt.update(|d, tx| {
        d.set_line_height(2.0);
        d.next_cursor_style();
        d.next_cursor_style();
        d.next_cursor_thickness();
        d.next_cursor_thickness();
        d.toggle_cursor_rounded();
        tx.instant();
    });
    settle_ticks(&mut rt);
    assert!(
        tall(&rt) > before.0 + 10.0,
        "taller lines: {} vs {}",
        tall(&rt),
        before.0
    );
    let bar = element(&rt, "sample-cursor");
    assert!(
        (bar.rect[2] - 3.0).abs() < 1e-3,
        "a thick bar: {:?} from {:?}",
        bar.rect,
        before.1
    );
    assert!(bar.radius > 1.0, "rounded");
}
