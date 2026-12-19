//! Real Rune layout, accessibility and GPU frames for the Settings surface.

use rune::accesskit::Action;
use rune::{Cx, El, Env, Key, KeyEvent, Mods, Runtime};

use super::*;
use crate::desk::updates::Work;
use crate::test_support::drive::rect;

mod a11y;
mod choices;
mod descriptions;
mod editing;
mod keyboard;
#[cfg(target_os = "macos")]
mod mac;
mod modes;
mod motion;
mod overflow;
mod pair;
mod quick;
mod reach;
mod size_controls;
mod themes;

#[test]
fn square_corners_apply_live_in_phone_appearance() {
    let mut rt = runtime((320.0, 568.0), true);
    rt.update(|d, tx| {
        d.settings_category(Category::Appearance);
        tx.instant();
    });
    rt.frame(1.0);
    for key in [
        "settings-notice-corner",
        "set-hover-peek",
        "set-tab-previews",
        "interface-size",
        "interface-smaller",
        "interface-bigger",
    ] {
        assert!(rt.find(key).is_none(), "{key} is desktop only");
    }
    let key = "set-square-phone-corners";
    let rounded = super::super::phone::page_look(&rt.state);
    assert!(rounded.radius.lg > 0.0);
    assert!(rt.accessibility_action(key, Action::Click, None));
    rt.frame(2.0);
    let square = super::super::phone::page_look(&rt.state);
    assert_eq!(square.radius.lg, 0.0);
    assert_eq!(square.radius.full, 0.0);
    assert_eq!(square.kit.radius.md, 0.0);
    assert_ne!(rounded.version, square.version);
    assert!(rect(&rt, key)[3] >= 44.0);
    assert!(rt.accessibility_action(key, Action::Click, None));
    rt.frame(3.0);
    assert_eq!(
        super::super::phone::page_look(&rt.state).version,
        rounded.version
    );
}

fn surface(desk: &Desk, cx: &mut Cx<Desk>) -> El {
    if desk.phone.is_none() {
        let ink = super::super::tokens_for(cx.system_dark(), desk.settings.theme);
        return view(desk, &ink);
    }
    // A phone's page takes the phone form's tokens, as its stage gives it.
    let page = view(desk, &super::super::phone::page_look(desk));
    // A phone's page sits in the stage under the top bar's slot, and
    // reaches up over it.
    rune::col()
        .w_full()
        .h_full()
        .child(rune::el().w_full().h(super::super::phone::top_bar_slot()))
        .child(rune::col().grow(1.0).w_full().min_h(0.0).child(page))
}

fn runtime(size: (f32, f32), phone: bool) -> Runtime<Desk> {
    let mut desk = crate::test_support::settings_window().with_phone(phone);
    desk.settings.theme = crate::theme::find("catppuccin-latte");
    let mut rt = crate::test_support::runtime(desk, surface, size, Env::new(false, 1.0));
    rt.on_key = Some(Desk::key);
    rt.frame(0.0);
    rt
}

#[test]
fn phone_categories_search_close_and_back_have_44_point_targets() {
    for size in [(393.0, 852.0), (320.0, 568.0)] {
        let mut rt = runtime(size, true);
        for key in Category::ALL
            .into_iter()
            .filter(|c| c.on_phone())
            .map(Category::key)
            .chain(["settings-close", "settings-query"])
        {
            rt.update(|_, tx| tx.scroll_into_view(key));
            rt.frame(1.0);
            let [x, y, w, h] = rect(&rt, key);
            assert!(w >= 44.0 && h >= 44.0, "{key}: {w}×{h}");
            assert!(x >= 0.0 && x + w <= size.0 + 0.5, "{key} fits horizontally");
            assert!(y >= 0.0 && y + h <= size.1 + 0.5, "{key} fits vertically");
        }
        assert!(rt.accessibility_action("settings-terminal", Action::Click, None));
        // The level slides in from the trailing edge: let it land.
        rt.frame(0.0);
        rt.frame(1.0);
        assert!(rt.find("settings-back").is_some());
        assert!(rt.find("text-size").is_some());
        for key in ["text-smaller", "text-bigger"] {
            let [x, _, w, h] = rect(&rt, key);
            assert!(w >= 44.0 && h >= 44.0);
            assert!(x + w <= size.0, "{key} stays in the card");
        }
    }
}

#[test]
fn minimum_desktop_rail_reveals_every_destination_by_tab_and_activates_it() {
    let mut rt = runtime((520.0, 360.0), false);
    assert!(rt.accessibility_action("settings-appearance", Action::Focus, None));
    for category in Category::ALL {
        rt.frame(1.0);
        rt.frame(1.0);
        let item = crate::ui::element(&rt, category.key());
        assert!(item.focused, "Tab reaches {}", category.name());
        assert!(
            item.visible[3] >= 47.0,
            "{} is scroll-revealed: {:?}",
            category.name(),
            item.visible
        );
        let rule = crate::ui::element(&rt, "settings-header-rule").rect;
        let panel = crate::ui::element(&rt, "settings").rect;
        assert!(
            item.visible[1] >= rule[1] + rule[3]
                && item.visible[1] + item.visible[3] <= panel[1] + panel[3],
            "{} stays between panel header and bottom: {:?} in {panel:?}",
            category.name(),
            item.visible
        );
        rt.key(crate::keys::plain(Key::Text(" ".into())));
        rt.frame(1.0);
        assert_eq!(rt.state.settings_ui.category, Some(category));
        rt.frame(1.0);
        let selected = crate::ui::element(&rt, category.key());
        assert!(
            selected.visible[3] >= 47.0,
            "activated {} remains revealed: {:?}",
            category.name(),
            selected.visible
        );
        rt.key(crate::keys::plain(Key::Tab));
    }
}

#[test]
fn phone_typography_and_wrapping_fit_long_labels_and_values_without_shrinking() {
    let mut rt = runtime((320.0, 568.0), true);
    rt.update(|d, tx| {
        tx.instant();
        d.settings.theme = crate::theme::find("catppuccin-mocha");
        d.machines.current = Some("a-very-long-remote-machine-name.example".into());
    });
    rt.frame(1.0);
    // The phone reads a role up: lead for body, body for caption.
    let t = super::super::phone::page_look(&rt.state);
    assert_eq!(super::primary(&t), t.ty.lead);
    assert_eq!(super::secondary(&t), t.ty.body);
    assert!(super::primary(&t).size > t.ty.body.size);
    for category in Category::ALL.into_iter().filter(|c| c.on_phone()) {
        let [x, _, width, height] = rect(&rt, category.key());
        assert!(height >= 44.0, "{}", category.name());
        assert!(x >= 0.0 && x + width <= 320.0);
    }
    assert_eq!(rect(&rt, Category::About.key())[3], 44.0);
    for item in rt.elements().into_iter().filter(|el| el.text.is_some()) {
        assert!(
            item.rect[0] >= 0.0 && item.rect[0] + item.rect[2] <= 320.5,
            "text must wrap inside phone: {:?} {:?}",
            item.text,
            item.rect
        );
    }
}

#[test]
fn ax5_phone_settings_stack_category_values_and_fit_the_search_line() {
    let mut desk = crate::test_support::settings_window().with_phone(true);
    desk.set_accessibility(false, "UICTContentSizeCategoryAccessibilityXXXL");
    desk.settings.theme = crate::theme::find("catppuccin-mocha");
    let mut rt =
        crate::test_support::runtime(desk, crate::ui::view, (320.0, 568.0), Env::new(true, 2.0));
    rt.frame(1.0);
    rt.frame(1.0);
    let category = crate::ui::element(&rt, "settings-appearance");
    let elements = rt.elements();
    let copy = |words: &str| {
        elements
            .iter()
            .find(|e| {
                e.path.starts_with(&format!("{}/", category.path))
                    && e.text.as_deref() == Some(words)
            })
            .unwrap()
            .rect
    };
    let title = copy("Appearance");
    let value = copy("Catppuccin Mocha");
    assert!((title[0] - value[0]).abs() < 0.5);
    assert!(title[1] + title[3] <= value[1]);

    let tokens = Tokens::for_phone(
        &rt.state,
        true,
        rt.state.settings.theme,
        super::super::tokens::phone::Scale::Free,
    );
    assert!(rect(&rt, "settings-query")[3] >= tokens.ty.lead.line_px() - 0.5);
}

#[test]
fn native_search_editing_and_tab_do_not_change_preferences() {
    let mut rt = runtime((1100.0, 720.0), false);
    let before = rt.state.settings.clone();
    assert!(rt.accessibility_action("settings-query", Action::Focus, None));
    rt.key(crate::keys::plain(Key::Text("clipboard".into())));
    rt.frame(0.0);
    assert_eq!(rt.state.settings_ui.query.text, "clipboard");
    assert!(rt.find("set-copy-select").is_some());
    rt.key(crate::keys::plain(Key::Tab));
    rt.frame(0.0);
    assert_eq!(rt.state.settings, before);
    assert_eq!(rt.state.settings_ui.query.text, "clipboard");
}

fn assert_search_caret_centered(rt: &Runtime<Desk>) {
    let query = crate::ui::element(rt, "settings-query");
    let [_, y, _, h] = query.rect;
    let [_, caret_y, _, caret_h] = query.caret.expect("focused search has a native caret");
    assert!(
        h >= 44.0,
        "the complete native field remains a 44-point target"
    );
    assert!(
        (caret_y + caret_h / 2.0 - y - h / 2.0).abs() <= 1.0,
        "caret {caret_y} + {caret_h}/2 must align with field {y} + {h}/2"
    );
}

#[test]
fn search_placeholder_and_typed_caret_are_centered_in_the_full_touch_field() {
    for (phone, size) in [
        (false, (1100.0, 720.0)),
        (true, (393.0, 852.0)),
        (true, (320.0, 568.0)),
    ] {
        let mut rt = runtime(size, phone);
        assert!(rt.accessibility_action("settings-query", Action::Focus, None));
        rt.frame(0.0);
        assert_search_caret_centered(&rt);
        rt.key(crate::keys::plain(Key::Text("clipboard".into())));
        rt.frame(0.0);
        assert_eq!(rt.state.settings_ui.query.text, "clipboard");
        assert_search_caret_centered(&rt);
    }
}

#[test]
fn touching_clear_keeps_the_search_keyboard_and_draft_blur_preserves_text() {
    let mut rt = runtime((393.0, 852.0), true);
    assert!(rt.accessibility_action("settings-query", Action::Focus, None));
    rt.key(crate::keys::plain(Key::Text("clipboard".into())));
    rt.frame(0.0);
    let (x, y) = rt.find("settings-clear").unwrap();
    rt.touch(1, rune::TouchPhase::Started, x, y, 0.0);
    rt.touch(1, rune::TouchPhase::Ended, x, y, 0.05);
    rt.frame(0.0);
    assert!(rt.state.settings_ui.query.text.is_empty());
    assert!(rt.state.settings_search_focused());
    rt.update(|d, tx| {
        d.settings_soft(&crate::keys::plain(Key::Text("copy".into())), tx);
        d.blur_settings_search(tx);
    });
    rt.frame(0.0);
    assert_eq!(rt.state.settings_ui.query.text, "copy");
    assert!(!rt.state.settings_search_focused());
}

fn downloading(rt: &mut Runtime<Desk>) {
    rt.update(|d, tx| {
        tx.instant();
        d.settings_category(Category::About);
        d.updater.install = Ok("/not-an-installed-app".into());
        d.updater.work = Work::Downloading(42);
    });
    rt.frame(0.0);
}

#[test]
fn updater_progress_and_actions_fit_narrow_settings() {
    let mut rt = runtime((320.0, 568.0), true);
    downloading(&mut rt);
    let [x, _, w, _] = rect(&rt, "update-progress");
    assert!(
        w > 0.0 && x + w <= 320.0,
        "progress fills its card, not a fixed 524 points"
    );
    rt.update(|d, _| {
        d.updater.work = Work::Idle;
        d.updater.staged = Some("0.2.0".into());
    });
    rt.frame(0.0);
    for key in ["update-act-settings", "update-check"] {
        let [x, _, w, h] = rect(&rt, key);
        assert!(
            x >= 0.0 && x + w <= 320.0 && h >= 44.0,
            "{key}: {x} {w} {h}"
        );
    }
}

#[test]
fn phone_update_preference_text_shares_the_card_content_gutter() {
    let mut rt = runtime((320.0, 568.0), true);
    downloading(&mut rt);
    let elements = rt.elements();
    let x = |text: &str| {
        elements
            .iter()
            .find(|el| el.text.as_deref() == Some(text))
            .unwrap()
            .rect[0]
    };
    assert_eq!(x("Check automatically"), x("Downloading… 42%"));
    assert_eq!(
        x("At launch and every six hours. Nothing installs without a click."),
        x("Downloading… 42%")
    );
}

/// Every word Settings draws reaches 4.5:1 on both its grounds (the sheet
/// and its cards), and the control outline 3:1 (D4), for the house
/// look and every built-in theme in both modes.
#[test]
fn settings_ink_keeps_text_and_control_contrast_on_its_surfaces() {
    let lut = phux_design::Params::house().srgb_lut;
    for theme in std::iter::once(None).chain(crate::theme::all().map(Some)) {
        for dark in [true, false] {
            let t = crate::ui::Tokens::resolve(&crate::ui::tokens::Inputs {
                theme: theme.copied(),
                ..crate::ui::tokens::Inputs::system(dark)
            });
            let r = &t.roles;
            let name = theme.map_or("house", |t| t.id);
            for ground in [r.layer.sidebar, r.layer.raised].map(phux_design::Rgba8::rgb) {
                let reads =
                    |ink: phux_design::Rgba8| phux_design::solve::contrast(ink.rgb(), ground, lut);
                for ink in [r.text.text, r.text.dim, r.text.faint, r.accent.accent_text] {
                    assert!(reads(ink) >= 4.5, "{name} dark={dark}: {ink:?}");
                }
                assert!(reads(r.border.control) >= 3.0, "{name}: control outline");
            }
        }
    }
}

/// Offscreen frames of one window size, named `{name}{suffix}`.
struct Camera<'g> {
    gpu: &'g rune::render::Gpu,
    renderer: rune::render::Renderer,
    size: (u32, u32),
    name: String,
}

impl<'g> Camera<'g> {
    fn new(gpu: &'g rune::render::Gpu, size: (u32, u32), name: impl Into<String>) -> Self {
        let renderer = rune::render::Renderer::new(&gpu.device, rune::render::OFFSCREEN_FORMAT);
        Self {
            gpu,
            renderer,
            size,
            name: name.into(),
        }
    }

    /// Paint `rt`, assert the frame is not blank, and keep it under
    /// `settings` under `RUNE_SNAP_DIR`.
    fn shoot(&mut self, rt: &mut Runtime<Desk>, suffix: &str) {
        let (size, name) = (self.size, format!("{}{suffix}", self.name));
        // A focus reveal commits its scroll after layout. Paint the following
        // frame too, rather than exporting the previous frame's draw instances.
        rt.frame(1.0);
        rt.frame(1.0);
        let pixels = crate::ui::offscreen(self.gpu, &mut self.renderer, rt, size);
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[0] != pixel[1])
        );
        crate::test_support::snap::frame("settings", &name, rt, size, &pixels, &name);
    }
}

#[test]
fn settings_native_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for (phone, size, name) in [
        (false, (1100, 720), "desktop"),
        (false, (640, 360), "desktop-min"),
        (false, (520, 360), "desktop-narrow"),
        (true, (393, 852), "phone"),
        (true, (320, 568), "small"),
    ] {
        let mut rt = runtime((size.0 as f32, size.1 as f32), phone);
        let mut camera = Camera::new(gpu, size, name);
        camera.shoot(&mut rt, "");
        rt.update(|d, tx| {
            tx.instant();
            d.settings_category(Category::Terminal);
        });
        rt.frame(0.0);
        camera.shoot(&mut rt, "-terminal");
        downloading(&mut rt);
        camera.shoot(&mut rt, "-updates");
        rt.update(|d, tx| {
            tx.instant();
            d.settings_ui.category = None;
            d.settings.theme = crate::theme::find("catppuccin-mocha");
        });
        rt.frame(0.0);
        camera.shoot(&mut rt, "-dark");
        assert!(rt.accessibility_action("settings-query", Action::Focus, None));
        rt.key(crate::keys::plain(Key::Text("clipboard".into())));
        rt.frame(0.0);
        camera.shoot(&mut rt, "-typed-search");
        rt.update(crate::desk::Desk::clear_settings_search);
        rt.key(crate::keys::plain(Key::Text("no-such-setting".into())));
        rt.frame(0.0);
        camera.shoot(&mut rt, "-no-match");
        if !phone {
            rt.update(|d, tx| {
                tx.instant();
                d.clear_settings_search(tx);
                d.blur_settings_search(tx);
            });
            rt.frame(0.0);
            assert!(rt.accessibility_action("settings-appearance", Action::Focus, None));
            rt.frame(1.0);
            for _ in 1..Category::ALL.len() {
                rt.key(crate::keys::plain(Key::Tab));
                rt.frame(1.0);
                rt.frame(1.0);
            }
            rt.key(crate::keys::plain(Key::Text(" ".into())));
            rt.frame(1.0);
            assert_eq!(rt.state.settings_ui.category, Some(Category::About));
            camera.shoot(&mut rt, "-about-revealed");
        }
    }
}

fn theme_scene(desk: &Desk, cx: &mut Cx<Desk>) -> El {
    if desk.palette_open {
        // Render the existing palette through its actual phone composition.
        crate::ui::view(desk, cx)
    } else {
        // The parent supplies this stage in the integrated phone shell.
        surface(desk, cx)
    }
}

fn theme_query(rt: &mut Runtime<Desk>) {
    assert!(rt.accessibility_action("settings-theme", Action::Click, None));
    rt.frame(1.0);
    assert!(rt.state.palette_open);
    rt.key(crate::keys::plain(Key::Text("nord".into())));
    rt.frame(1.0);
    assert_eq!(rt.state.settings.theme, crate::theme::find("nord"));
}

/// Mobile appearance and real theme palette render accept and cancel.
#[test]
fn settings_appearance_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for (size, name) in [((393, 852), "phone"), ((320, 568), "small")] {
        let mut desk = crate::test_support::settings_window().with_phone(true);
        desk.settings_category(Category::Appearance);
        desk.settings.theme = crate::theme::find("catppuccin-latte");
        let before = desk.settings.theme;
        let mut rt = crate::test_support::runtime(
            desk,
            theme_scene,
            (size.0 as f32, size.1 as f32),
            Env::new(false, 1.0),
        );
        rt.on_key = Some(Desk::key);
        rt.frame(1.0);
        let mut camera = Camera::new(gpu, size, name);
        camera.shoot(&mut rt, "-appearance-before");
        theme_query(&mut rt);
        camera.shoot(&mut rt, "-appearance-chooser");
        rt.key(crate::keys::plain(Key::Escape));
        rt.frame(1.0);
        assert!(rt.state.settings_open);
        assert!(!rt.state.palette_open);
        assert_eq!(rt.state.settings.theme, before);
        camera.shoot(&mut rt, "-appearance-cancel");
        theme_query(&mut rt);
        rt.key(crate::keys::plain(Key::Enter));
        rt.frame(1.0);
        assert!(rt.state.settings_open);
        assert!(!rt.state.palette_open);
        assert_eq!(rt.state.settings.theme, crate::theme::find("nord"));
        camera.shoot(&mut rt, "-appearance-accepted");
    }
}

#[test]
fn typing_with_no_field_focused_starts_a_search() {
    let mut rt = runtime((1100.0, 720.0), false);
    rt.frame(0.0);
    assert!(!rt.state.settings_ui.query.focused);
    for c in ["c", "l", "i", "p"] {
        rt.key(crate::keys::plain(Key::Text(c.into())));
        rt.frame(0.0);
    }
    assert_eq!(rt.state.settings_ui.query.text, "clip");
    assert!(rt.find("set-copy-select").is_some());
    // A chord is a command, never the start of a search.
    rt.state.settings_ui.query.clear();
    rt.state.settings_ui.query.focused = false;
    rt.key(KeyEvent {
        key: Key::Text("q".into()),
        mods: Mods {
            ctrl: true,
            ..Mods::default()
        },
    });
    rt.frame(0.0);
    assert!(rt.state.settings_ui.query.text.is_empty());
}
