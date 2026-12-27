use super::*;
use crate::desk::phone::navigation::Page;
use crate::ui::tokens::phone::Scale;

fn contrast(a: Color, b: Color) -> f32 {
    crate::theme::contrast(a, b)
}

/// A desktop-hosted phone with a terminal on screen and `tabs` tabs.
fn phone_desk(tabs: u8) -> Desk {
    let mut desk = crate::test_support::settings_window().with_phone(true);
    desk.settings_open = false;
    // Keyboard down, so the tab strip shows; typing tucks it away.
    desk.phone.as_mut().expect("a phone").keyboard = false;
    desk.connection.tabs.list = (0..tabs)
        .map(|i| crate::desk::Tab {
            stacked: Vec::new(),
            locked: false,
            id: [i; 16],
            name: format!("tab {i}"),
            resources: Vec::new(),
            active: i == 0,
        })
        .collect();
    desk
}

fn runtime(desk: Desk, size: (f32, f32)) -> rune::Runtime<Desk> {
    let mut rt =
        crate::test_support::runtime(desk, crate::ui::view, size, rune::Env::new(false, 1.0));
    for frame in 0..3 {
        rt.frame(f64::from(frame));
    }
    rt
}

/// Every node of the accessibility tree, flattened.
fn nodes(tree: &rune::rune_json::Value, out: &mut Vec<rune::rune_json::Value>) {
    out.push(tree.clone());
    for child in tree["children"].as_array().into_iter().flatten() {
        nodes(child, out);
    }
}

#[test]
fn controls_take_their_ground_not_the_os_appearance() {
    let desk = phone_desk(1);
    for ground in [Color::BLACK, Color::WHITE] {
        let t = Tokens::for_phone(&desk, Tokens::dark_ground(ground), None, Scale::GridCapped);
        let text = t.roles.text.text.paint();
        assert_ne!(crate::theme::on_fill(text), crate::theme::on_fill(ground));
        assert!(contrast(text, ground) >= 4.5);
        // The state ink reads on the control surface, too.
        assert!(contrast(text, t.roles.layer.raised.paint()) >= 4.5);
        assert!(contrast(t.roles.text.dim.paint(), t.roles.layer.raised.paint()) >= 4.5);
    }
}

#[test]
fn a_phone_takes_its_sheets_from_the_theme_or_the_ground_never_the_system() {
    let mut desk = crate::test_support::settings_window().with_phone(true);
    desk.settings.theme = None;
    desk.settings_open = false;
    // Before a frame arrives the phone already uses its terminal palette.
    for (dark, theme) in [(true, "phux"), (false, "phux-light")] {
        desk.follow_appearance(dark);
        let expected = crate::theme::color(crate::theme::find(theme).unwrap().background);
        assert_eq!(super::ground::terminal_ground(&desk), expected);
        assert_eq!(edge_color(&desk), expected);
    }
    desk.follow_appearance(true);
    let sheets = page_look(&desk);
    assert_eq!(
        crate::theme::on_fill(sheets.roles.layer.raised.paint()),
        Color::WHITE
    );
    let light = crate::theme::all().find(|theme| !theme.dark);
    desk.settings.theme = light;
    let sheets = page_look(&desk);
    assert_eq!(
        crate::theme::on_fill(sheets.roles.layer.raised.paint()),
        Color::BLACK
    );
    desk.open_phone_sessions();
    // The drawer is glass over the terminal: UIKit continues the layer it
    // is tinted with.
    assert!(
        sheets
            .glass(
                crate::ui::tokens::GlassSurface::PhoneBar,
                sheets.glass_tint_layer(),
            )
            .is_some(),
        "the drawer is glass"
    );
    assert_eq!(
        edge_color(&desk),
        sheets.glass_tint_layer().paint(),
        "UIKit continues the drawer's glass"
    );
    desk.set_reduce_transparency(true);
    let sheets = page_look(&desk);
    assert_eq!(
        edge_color(&desk),
        sheets.roles.layer.ground.paint(),
        "an opaque drawer is the navigation page's theme"
    );
    desk.settings_open = true;
    assert_eq!(
        edge_color(&desk),
        sheets.roles.layer.raised.paint(),
        "the phone Settings surface reaches its safe areas"
    );
}

#[test]
fn native_switcher_continues_its_opaque_ground_outside_the_safe_area() {
    let mut desk = phone_desk(1);
    desk.native = Some(crate::mobile::Platform::test());
    desk.settings.theme = crate::theme::find("phux-light");
    desk.phone.as_mut().unwrap().page = Some(Page::Switcher);
    let look = page_look(&desk);
    assert_ne!(look.glass_tint_layer(), look.roles.layer.ground);
    assert_eq!(edge_color(&desk), look.roles.layer.ground.paint());
}

#[test]
fn the_active_tab_is_brought_whole_into_the_strip() {
    let mut desk = crate::test_support::settings_window().with_phone(true);
    desk.settings_open = false;
    desk.connection.tabs.list = (0..6u8)
        .map(|i| crate::desk::Tab {
            stacked: Vec::new(),
            locked: false,
            id: [i; 16],
            name: format!("a tab with a long name {i}"),
            resources: Vec::new(),
            active: i == 0,
        })
        .collect();
    desk.phone.as_mut().expect("a phone").keyboard = false;
    let mut rt = crate::test_support::runtime(
        desk,
        crate::ui::view,
        (393.0, 852.0),
        rune::Env::new(false, 1.0),
    );
    rt.frame(0.0);
    let strip = rt.presented("phone-tabs").expect("the strip").0;
    let row = rt.presented("phone-tab-strip").expect("the strip's row").0;
    assert!(
        (row[3] - 44.0).abs() < 0.5,
        "the tab row is one touch target tall, not {}",
        row[3]
    );
    let before = rt.presented("phone-tab-5").expect("the last tab").0;
    assert!(
        before[0] + before[2] > strip[0] + strip[2],
        "six tabs overflow the strip"
    );
    rt.update(|desk, tx| {
        desk.connection.tabs.list[0].active = false;
        desk.connection.tabs.list[5].active = true;
        desk.reveal_active_tab(tx);
    });
    for frame in 1..120 {
        rt.frame(f64::from(frame) / 60.0);
    }
    let tab = rt.presented("phone-tab-5").expect("the last tab").0;
    assert!(
        tab[0] >= strip[0] && tab[0] + tab[2] <= strip[0] + strip[2] + 0.5,
        "the active tab spans {}..{}, the strip {}..{}",
        tab[0],
        tab[0] + tab[2],
        strip[0],
        strip[0] + strip[2]
    );
}

/// Audit row 29: every control the phone draws is a 44-point
/// target in the accessibility tree. The drawn keyboard's letters keep the
/// system keyboard's width; they are 44 tall.
#[test]
fn every_phone_control_is_a_touch_target() {
    // Typing shows the drawn keys; with the keyboard down the tabs show.
    for keyboard in [true, false] {
        let mut desk = phone_desk(3);
        desk.phone.as_mut().expect("a phone").keyboard = keyboard;
        let rt = runtime(desk, (320.0, 568.0));
        let mut all = Vec::new();
        nodes(&rt.accessibility_json(), &mut all);
        let mut checked = 0;
        for node in &all {
            let Some(key) = node["key"].as_str() else {
                continue;
            };
            let pressable = node["actions"]
                .as_array()
                .is_some_and(|a| a.iter().any(|a| a == "click"));
            if !key.starts_with("phone-") || !pressable {
                continue;
            }
            let b = node["bounds"].as_array().expect("bounds");
            let (w, h) = (b[2].as_f64().unwrap(), b[3].as_f64().unwrap());
            assert!(h >= 44.0, "{key} is {h} tall");
            if !key.starts_with("phone-cap-") {
                assert!(w >= 44.0, "{key} is {w} wide");
            }
            checked += 1;
        }
        let shown: &[&str] = if keyboard {
            &[
                "phone-cap-113",
                "phone-command",
                "phone-key-Escape",
                "phone-pad",
                "phone-keyboard-toggle",
            ]
        } else {
            assert!(rt.find("phone-accessory").is_none());
            &["phone-tab-0", "phone-tab-new"]
        };
        for key in ["phone-back", "phone-place", "phone-more"]
            .iter()
            .chain(shown)
        {
            assert!(
                all.iter().any(|n| n["key"] == *key),
                "{key} is in the accessibility tree"
            );
        }
        assert!(
            checked >= if keyboard { 10 } else { 5 },
            "only {checked} controls"
        );
    }
}

/// Status is colour, mark and word: a tab with a terminal that needs you
/// says so to a screen reader, not only with a mark.
#[test]
fn a_waiting_tab_names_its_state() {
    use phux_protocol::ids::{ResourceId, SessionId, WindowId};
    use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot};
    let mut desk = phone_desk(2);
    let id = ResourceId::local(7);
    let snapshot = SessionSnapshot::new(SessionId::new(1), WindowId::new(1), id.clone())
        .with_sessions(vec![SessionInfo::new(SessionId::new(1), "work")])
        .with_resources(vec![
            ResourceInfo::new(id.clone(), WindowId::new(1), 80, 24)
                .with_session(Some(SessionId::new(1)))
                .with_title(Some("review".into())),
        ]);
    desk.connection.topology = Some(phux_client_runtime::control::Topology::from_snapshot(
        &snapshot,
    ));
    desk.connection.tabs.list[1].resources = vec![id.clone()];
    desk.activities.apply(
        &crate::test_support::server::agent_metadata(
            id,
            Some(&serde_json::json!({"name": "claude", "kind": "claude", "state": "blocked"})),
        ),
        &[],
    );
    let rt = runtime(desk, (393.0, 852.0));
    let mut all = Vec::new();
    nodes(&rt.accessibility_json(), &mut all);
    let field = |key: &str, field: &str| {
        all.iter()
            .find(|n| n["key"] == key)
            .and_then(|n| n[field].as_str().map(str::to_owned))
    };
    // Named as the desktop's strip names it, its loudest state's word
    // spoken after the name.
    assert_eq!(field("phone-tab-0", "name").as_deref(), Some("tab 0"));
    assert_eq!(field("phone-tab-0", "description"), None);
    assert_eq!(field("phone-tab-1", "name").as_deref(), Some("tab 1"));
    assert_eq!(
        field("phone-tab-1", "description").as_deref(),
        Some("needs you")
    );
}

/// The phone paints no glass of its own outside the session dock,
/// and Reduce Transparency from the host takes even that away.
#[test]
fn reduce_transparency_from_the_host_drops_the_dock_glass() {
    let mut rt = runtime(phone_desk(2), (320.0, 568.0));
    let blurs = |rt: &rune::Runtime<Desk>| {
        rt.instances
            .iter()
            .filter(|i| i.kind() == Some(rune::render::Kind::BackdropBlur))
            .count()
    };
    assert_eq!(blurs(&rt), 0, "the terminal's chrome is opaque");
    rt.update(|d, tx| {
        d.open_phone_sessions();
        tx.instant();
    });
    rt.frame(4.0);
    rt.frame(5.0);
    assert_eq!(blurs(&rt), 1, "the dock is the phone's one glass");
    let before = page_look(&rt.state).version;
    rt.update(|d, tx| {
        assert!(d.set_accessibility(true, "UICTContentSizeCategoryL"));
        tx.instant();
    });
    rt.frame(6.0);
    rt.frame(7.0);
    let after = page_look(&rt.state).version;
    assert_ne!(before, after, "memos see the change");
    assert_eq!(blurs(&rt), 0, "the dock falls back to its opaque layer");
}

/// The host's text size reaches the phone's type: pages follow it freely,
/// the chrome beside the grid stops at its cap.
#[test]
fn the_reported_text_size_scales_the_phone_type() {
    let mut desk = phone_desk(2);
    let base = ground_look(&desk).phone.label.size;
    assert!(desk.set_accessibility(false, "UICTContentSizeCategoryAccessibilityXXXL"));
    let chrome = ground_look(&desk).phone.label.size;
    let page = page_look(&desk).phone.label.size;
    let cap = crate::desk::accessibility::GRID_CAP;
    assert!((chrome - base * cap).abs() < 0.01, "{chrome}");
    assert!(page > chrome);
}
