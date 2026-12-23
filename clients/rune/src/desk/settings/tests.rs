use rune::Runtime;
use rune::a11y::{Action, ActionData};
use rune::prefs::Prefs;
use rune::rune_json::{Value, json};

use crate::desk::SettingsCategory as Category;
use crate::desk::{Desk, NoticeKind};
use crate::grid::{MAX_FONT_SIZE, MIN_FONT_SIZE};

/// The first node at or under `node` with `field` equal to `want`.
fn find_by<'a>(node: &'a Value, field: &str, want: &str) -> &'a Value {
    fn walk<'a>(node: &'a Value, field: &str, want: &str) -> Option<&'a Value> {
        if node[field] == want {
            return Some(node);
        }
        node["children"]
            .as_array()?
            .iter()
            .find_map(|child| walk(child, field, want))
    }
    walk(node, field, want).unwrap_or_else(|| panic!("no {field} {want} in the accessibility tree"))
}

fn find<'a>(node: &'a Value, key: &str) -> &'a Value {
    find_by(node, "key", key)
}

fn runtime(desk: Desk) -> Runtime<Desk> {
    let mut runtime = crate::test_support::app(desk, (1100.0, 720.0), 2.0);
    runtime.on_key = Some(Desk::key);
    runtime.frame(0.0);
    runtime
}

fn checked(on: bool) -> &'static str {
    if on { "checked" } else { "unchecked" }
}

mod navigation;
mod pairing;

#[test]
fn settings_read_and_change_through_a_screen_reader() {
    let mut desk = crate::test_support::window();
    desk.settings_open = true;
    desk.settings_category(Category::Terminal);
    let mut runtime = runtime(desk);
    let tree = runtime.accessibility_json();
    assert_eq!(find(&tree, "settings-scrim")["name"], "Settings");
    assert_eq!(find(&tree, "settings-close")["name"], "Close");

    let on = runtime.state.settings.copy_on_select;
    let switch = find(&tree, "set-copy-select");
    assert_eq!(switch["role"], "switch");
    assert_eq!(switch["name"], "Copy on select");
    assert!(
        switch["states"]
            .as_array()
            .unwrap()
            .contains(&json!(checked(on)))
    );
    // Its words and drawing are what the name and state already say.
    assert!(switch.get("children").is_none(), "{switch}");
    assert!(runtime.accessibility_action("set-copy-select", Action::Click, None));
    runtime.frame(1.0 / 60.0);
    assert_eq!(runtime.state.settings.copy_on_select, !on);
    let switch = find(&runtime.accessibility_json(), "set-copy-select").clone();
    assert!(
        switch["states"]
            .as_array()
            .unwrap()
            .contains(&json!(checked(!on)))
    );

    let size = runtime.state.settings.font_size;
    let stepper = find(&tree, "text-size");
    assert_eq!(stepper["role"], "slider");
    assert_eq!(stepper["value"], format!("{size:.0} pt"));
    assert_eq!(
        stepper["range"],
        json!([size, MIN_FONT_SIZE, MAX_FONT_SIZE, 1.0])
    );
    assert_eq!(find(&tree, "text-bigger")["name"], "Larger text");
    let want = if size + 3.0 <= MAX_FONT_SIZE {
        size + 3.0
    } else {
        size - 3.0
    };
    let data = Some(ActionData::NumericValue(f64::from(want)));
    assert!(runtime.accessibility_action("text-size", Action::SetValue, data));
    runtime.frame(2.0 / 60.0);
    assert_eq!(runtime.state.settings.font_size, want);
}

/// A tip's offer is a named button; pressing it runs the action and
/// takes the toast down.
#[test]
fn an_offer_is_a_button_that_runs_its_action() {
    let mut desk = crate::test_support::window();
    desk.offer("New here?", "Show me", Desk::show_essentials);
    let mut runtime = runtime(desk);
    let tree = runtime.accessibility_json();
    assert_eq!(find_by(&tree, "role", "status")["name"], "New here?");
    assert!(runtime.find("toast-offer").is_none(), "click for actions");
    assert!(runtime.accessibility_action("toast", Action::Click, None));
    runtime.frame(1.0 / 60.0);
    let tree = runtime.accessibility_json();
    assert_eq!(find(&tree, "toast-offer")["name"], "Show me");
    assert!(runtime.accessibility_action("toast-offer", Action::Click, None));
    runtime.frame(1.0 / 60.0);
    assert!(runtime.state.palette_open);
    assert_eq!(runtime.state.palette_mode, crate::palette::Mode::Essentials);
    assert!(runtime.state.notice.is_none(), "the offer goes once taken");
}

/// The tour is offered once per install, not once per window or connection.
#[test]
fn the_tour_is_offered_once() {
    let mut desk = crate::test_support::window();
    desk.offer_tour();
    let first = desk
        .notice
        .clone()
        .expect("a first connection offers the tour");
    assert_eq!(first.kind, NoticeKind::Tip);
    assert!(first.action.is_some());
    desk.clear_notices();
    desk.offer_tour();
    assert!(
        desk.notice.is_none(),
        "an offer already made is not repeated"
    );
}

/// The copied table leaves `system-accent` out at its default, so an older
/// phux, whose `[rune]` refuses keys it doesn't know, still loads it.
#[test]
fn copied_settings_name_the_system_accent_only_when_on() {
    let mut desk = crate::test_support::settings_window();
    desk.settings.system_accent = false;
    let off = desk.config_table().to_toml();
    assert!(!off.contains("system-accent"), "{off}");
    let older = off.replace("[rune]\n", "");
    let older: toml::Value = toml::from_str(&older).unwrap();
    assert!(older.get("theme").is_some(), "the rest is still copied");

    desk.settings.system_accent = true;
    let on = desk.config_table().to_toml();
    assert!(on.contains("system-accent = true"), "{on}");
}

/// The Animation row steps Natural, Snappy, Off and back, each saved; the
/// copied table names it only off its default, and `[rune] motion` wins
/// over the saved choice and holds the row.
#[test]
fn the_animation_style_is_saved_copied_and_the_file_wins() {
    use phux_config_core::rune::MotionStyle;
    let mut desk = crate::test_support::settings_window();
    assert_eq!(desk.settings.motion, MotionStyle::Natural);
    assert!(!desk.config_table().to_toml().contains("motion"));
    desk.set_motion(MotionStyle::Snappy);
    assert_eq!(desk.motion_label(), "Snappy");
    assert_eq!(
        desk.prefs.get::<String>("motion").as_deref(),
        Some("snappy")
    );
    assert_eq!(
        super::Settings::load(&desk.prefs).motion,
        MotionStyle::Snappy
    );
    let copied = desk.config_table().to_toml();
    assert!(copied.contains("motion = \"snappy\""), "{copied}");
    let parsed = phux_config_core::loader::parse_client(&copied, std::path::Path::new("c.toml"));
    assert_eq!(parsed.unwrap().rune.motion, Some(MotionStyle::Snappy));
    desk.set_motion(MotionStyle::Off);
    assert_eq!(super::Settings::load(&desk.prefs).motion, MotionStyle::Off);
    desk.set_motion(MotionStyle::Natural);
    assert_eq!(desk.settings.motion, MotionStyle::Natural);

    desk.file.motion = Some(MotionStyle::Off);
    let settings = super::Settings::load(&desk.prefs).over(&desk.file);
    assert_eq!(settings.motion, MotionStyle::Off);
    desk.settings.motion = MotionStyle::Off;
    desk.set_motion(MotionStyle::Natural);
    assert_eq!(desk.settings.motion, MotionStyle::Off, "the file holds it");
}

#[test]
fn glass_is_saved_like_the_theme() {
    let mut desk = crate::test_support::settings_window();
    desk.set_glass(40);
    assert_eq!(super::Settings::load(&desk.prefs).glass, 40);
    desk.set_glass(250);
    assert_eq!(super::Settings::load(&desk.prefs).glass, 100, "clamped");
}

/// Labs is listed for everyone, and its switches set the flags every part
/// of phux reads; developer mode is a separate switch that leaves Labs be.
#[test]
fn labs_are_listed_without_developer_mode_and_a_lab_switch_takes_effect() {
    let mut desk = crate::test_support::window();
    desk.settings_open = true;
    desk.settings_category(Category::Developer);
    let mut runtime = runtime(desk);
    assert!(!runtime.state.developer_mode);
    assert!(
        runtime.find("settings-labs").is_some(),
        "listed for everyone"
    );

    assert!(runtime.accessibility_action("settings-labs", Action::Click, None));
    runtime.frame(1.0 / 60.0);
    assert_eq!(runtime.state.settings_ui.category, Some(Category::Labs));
    let key = format!("set-lab-{}", phux_config_core::labs::PREDICTIVE_ECHO);
    assert_eq!(find(&runtime.accessibility_json(), &key)["role"], "switch");
    assert_eq!(runtime.state.predictive_echo, None);
    assert!(runtime.accessibility_action(&key, Action::Click, None));
    runtime.frame(2.0 / 60.0);
    assert_eq!(runtime.state.predictive_echo, Some(true), "applies at once");
    assert_eq!(
        runtime
            .state
            .labs
            .get(phux_config_core::labs::PREDICTIVE_ECHO),
        Some(true)
    );

    runtime.update(|d, _| d.toggle_developer_mode());
    runtime.frame(3.0 / 60.0);
    assert!(runtime.state.developer_mode);
    assert_eq!(runtime.state.settings_ui.category, Some(Category::Labs));
    assert!(runtime.find("settings-labs").is_some());
}

#[test]
fn labs_is_listed_before_developer() {
    let shown: Vec<_> = Category::shown().collect();
    let at = shown
        .iter()
        .position(|c| *c == Category::Labs)
        .expect("listed");
    assert_eq!(shown[at + 1], Category::Developer);
}

/// A change made elsewhere (the terminal UI, `phux config labs`) is what
/// Settings shows next; turning developer mode off there keeps Labs open.
#[test]
fn labs_follow_the_file_as_it_changes() {
    let echo = phux_config_core::labs::PREDICTIVE_ECHO;
    let mut desk = crate::test_support::window();
    let mut labs = phux_config_core::LabsCfg::default();
    labs.flags.insert(echo.to_owned(), false);
    desk.adopt_labs(true, labs, Some(false));
    desk.settings_category(Category::Labs);
    assert!(desk.developer_mode);
    assert_eq!(desk.predictive_echo, Some(false));
    assert_eq!(desk.labs.get(echo), Some(false));

    desk.adopt_labs(false, phux_config_core::LabsCfg::default(), None);
    assert_eq!(desk.settings_ui.category, Some(Category::Labs));
    assert!(!desk.developer_mode);
    assert_eq!(desk.predictive_echo, None);
}
