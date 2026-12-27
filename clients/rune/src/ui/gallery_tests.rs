//! The chrome's gallery: the window's main surfaces with a populated
//! sidebar, painted through Rune's real renderer, on the desktop and the
//! phone, over the design fixture: six themes, the accessibility modes,
//! three locales and a page of forced states, in the `gallery` family
//! (`test_support::snap`).

use rune::{Env, Runtime};

use crate::desk::Desk;
use crate::test_support::drive::settle;
use crate::test_support::server;
use crate::theme::Theme;

mod a11y;
pub(super) mod fixture;
mod palette;
mod states;

use fixture::{Locale, Look};

use crate::test_support::{GALLERY, PHONE, SCALE};

/// A window attached to a populated server: three sessions, agents in
/// every state the wire carries, the first terminal on screen with real
/// output, named in `locale`.
fn window(
    size: (f32, f32),
    dark: bool,
    theme: Option<&'static Theme>,
    locale: Locale,
) -> Runtime<Desk> {
    window_on(size, dark, theme, locale, false)
}

fn window_on(
    size: (f32, f32),
    dark: bool,
    theme: Option<&'static Theme>,
    locale: Locale,
    phone: bool,
) -> Runtime<Desk> {
    window_with(size, dark, theme, locale, phone, false)
}

/// The window, its terminal split beside a second when `split`: the
/// first keeps the keyboard.
fn window_with(
    size: (f32, f32),
    dark: bool,
    theme: Option<&'static Theme>,
    locale: Locale,
    phone: bool,
    split: bool,
) -> Runtime<Desk> {
    let scene = crate::test_support::scene::Scene::new(|s| locale.say(s), split);
    let mut desk = scene.desk.with_phone(phone);
    desk.settings.theme = theme;
    let mut rt = crate::test_support::runtime(desk, crate::ui::view, size, Env::new(dark, SCALE));
    rt.on_key = Some(Desk::key);
    // The embedded client reports its own one-terminal graph on the first
    // frame; the fixture's replaces it after.
    rt.frame(0.0);
    rt.update(crate::test_support::scene::Scene::arrive(
        scene.topology,
        scene.agents,
    ));
    rt
}

/// The frame as the app shows it, in the `gallery` family.
fn paint(gpu: &rune::render::Gpu, rt: &mut Runtime<Desk>, size: (f32, f32), name: &str) -> Vec<u8> {
    server::paint(gpu, rt, size, SCALE, "gallery", name)
}

/// A surface page: its name and how the window opens it.
type Page = (&'static str, fn(&mut Desk));

/// The phone's terminal with three tabs: typing swaps the tab dock for
/// the key rail and puts the current tab number in the title. Painted as
/// `phone-terminal-tabs` and `phone-terminal-typing`.
#[test]
fn phone_terminal_chrome_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for (typing, name) in [
        (false, "phone-terminal-tabs"),
        (true, "phone-terminal-typing"),
    ] {
        let mut rt = window_on(PHONE, true, None, Locale::En, true);
        rt.update(move |d, _| {
            d.phone.as_mut().expect("a phone").keyboard = typing;
            d.connection.tabs.list = (0..3u8)
                .map(|i| crate::desk::Tab {
                    stacked: Vec::new(),
                    locked: false,
                    id: [i; 16],
                    name: ["claude", "zsh", "tests"][usize::from(i)].to_owned(),
                    resources: Vec::new(),
                    active: i == 1,
                })
                .collect();
        });
        settle(&mut rt);
        let height = |key: &str| rt.presented(key).expect(key).0[3];
        // Back, where you are and more on one touch-target row; the tabs
        // one row; the keys one row: every other point is the terminal's.
        assert!(height("phone-top") <= 48.5, "{}", height("phone-top"));
        let said = rt
            .elements()
            .iter()
            .any(|e| e.text.as_deref().is_some_and(|t| t.ends_with("tab 2/3")));
        if typing {
            assert!(height("phone-accessory") <= 48.5);
            assert!(rt.presented("phone-tab-strip").is_none(), "tucked away");
            assert!(said, "the title names the tab");
        } else {
            assert!(rt.presented("phone-accessory").is_none());
            assert!(height("phone-tab-strip") <= 44.5);
            assert!(!said, "the strip names it");
        }
        paint(gpu, &mut rt, PHONE, name);
    }
}

/// Two terminals side by side, the first with the keyboard, with the
/// sidebar open and folded: how focus reads among panes without a colour
/// of its own, and the split keeping its cards when the sidebar is away.
#[test]
fn gallery_split_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for dark in [true, false] {
        for folded in [false, true] {
            let mut rt = window_with(GALLERY, dark, None, Locale::En, false, true);
            settle(&mut rt);
            if folded {
                settle(&mut rt);
            }
            let tone = if dark { "dark" } else { "light" };
            let side = if folded { "-folded" } else { "" };
            paint(gpu, &mut rt, GALLERY, &format!("split-{tone}{side}"));
        }
    }
}

/// Under reduced motion a modal opens and closes in place: no scale on
/// its first frame, gone on the frame it closes.
#[test]
fn reduced_motion_opens_and_closes_without_movement() {
    let mut rt = window(GALLERY, true, None, Locale::En);
    rt.set_system_reduced_motion(true);
    settle(&mut rt);
    rt.update(|d, _| d.toggle_palette());
    rt.frame(3.016);
    let panel = crate::ui::element(&rt, "palette");
    assert!((panel.scale - 1.0).abs() < 1e-3, "scale {}", panel.scale);
    assert!(!panel.moving, "the palette moved under reduced motion");
    rt.update(|d, _| d.toggle_palette());
    rt.frame(3.032);
    assert!(
        rt.elements()
            .iter()
            .all(|e| e.key.as_deref() != Some("palette") || e.exiting),
        "the palette lingered under reduced motion"
    );
}

/// The glass budget over the gallery's surfaces with glass at its fullest:
/// at most four blurs on the desktop, the modal's among them, none inside
/// a one-layer ancestor; none at all under reduce transparency.
#[test]
fn glass_stays_within_its_budget() {
    let pages: [Page; 4] = [
        ("window", |_| {}),
        ("palette", Desk::toggle_palette),
        ("inbox", Desk::toggle_inbox),
        ("find", Desk::open_find),
    ];
    let mut drawn = 0;
    for look in [Look::HouseDark, Look::HouseLight] {
        for (page, open) in pages {
            let mut rt = window(GALLERY, look.dark(), look.theme(), Locale::En);
            rt.update(|d, _| {
                open(d);
            });
            settle(&mut rt);
            let n = crate::ui::glass_panels(&rt);
            assert!(n <= 4, "{page}-{}: {n} blurs", look.tag());
            // And as the renderer sees it: every backdrop blur drawn.
            let drawn_blurs = (rt.instances.iter())
                .filter(|i| i.kind() == Some(rune::render::Kind::BackdropBlur))
                .count();
            assert!(drawn_blurs <= 4, "{page}: {drawn_blurs} blurs drawn");
            drawn += n;
            rt.update(|d, _| {
                d.set_reduce_transparency(true);
            });
            settle(&mut rt);
            assert_eq!(
                crate::ui::glass_panels(&rt),
                0,
                "{page}: reduce transparency draws glass"
            );
        }
    }
    // Glass is macOS only (`Desk::glass`): the window is transparent there
    // alone, so elsewhere full glass still draws every panel opaque.
    {
        assert_eq!(drawn, 0, "glass drawn off macOS");
    }
}

/// The phone window in the house look's two modes.
#[test]
fn gallery_phone_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for look in [Look::HouseDark, Look::HouseLight] {
        let mut rt = window_on(PHONE, look.dark(), look.theme(), Locale::En, true);
        paint(gpu, &mut rt, PHONE, &format!("phone-{}", look.tag()));
        // iOS Bold Text: the chrome a stop heavier, the terminal's font as set.
        let mut rt = window_on(PHONE, look.dark(), look.theme(), Locale::En, true);
        rt.update(|d, _| {
            d.set_bold_text(true);
        });
        paint(
            gpu,
            &mut rt,
            PHONE,
            &format!("phone-bold-text-{}", look.tag()),
        );
        rt.update(|d, tx| {
            d.open_phone_sessions();
            tx.instant();
        });
        let name = format!("phone-bold-text-sessions-{}", look.tag());
        paint(gpu, &mut rt, PHONE, &name);
    }
}

/// Every accessibility mode in the house look's two modes.
#[test]
fn gallery_mode_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for look in [Look::HouseDark, Look::HouseLight] {
        let tag = look.tag();
        let fresh = || window(GALLERY, look.dark(), look.theme(), Locale::En);

        let mut rt = fresh();
        rt.set_system_increased_contrast(true);
        paint(gpu, &mut rt, GALLERY, &format!("mode-contrast-more-{tag}"));

        let mut rt = fresh();
        rt.set_system_increased_contrast(true);
        rt.update(|d, _| d.toggle_palette());
        paint(
            gpu,
            &mut rt,
            GALLERY,
            &format!("mode-contrast-more-palette-{tag}"),
        );

        let mut rt = fresh();
        rt.set_system_contrast(Some(crate::test_support::visual::forced_colors(
            look.dark(),
        )));
        paint(gpu, &mut rt, GALLERY, &format!("mode-forced-colors-{tag}"));

        let mut rt = fresh();
        rt.update(|d, _| {
            d.set_reduce_transparency(true);
        });
        paint(
            gpu,
            &mut rt,
            GALLERY,
            &format!("mode-reduce-transparency-{tag}"),
        );

        let mut rt = fresh();
        rt.set_system_reduced_motion(true);
        paint(gpu, &mut rt, GALLERY, &format!("mode-reduce-motion-{tag}"));
    }
}

/// The long pseudo-locale and Arabic in the house look's two modes.
#[test]
fn gallery_locale_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for locale in [Locale::PseudoLong, Locale::Arabic] {
        for look in [Look::HouseDark, Look::HouseLight] {
            let mut rt = window(GALLERY, look.dark(), look.theme(), locale);
            paint(
                gpu,
                &mut rt,
                GALLERY,
                &format!("locale-{}-{}", locale.tag(), look.tag()),
            );
        }
    }
}

/// The gallery paints the states page.
#[test]
fn gallery_states_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    // Focus is Rune's own ring on every focusable control, not one the
    // page paints: forced on, as DevTools forces `:focus-visible`.
    for look in [Look::HouseDark, Look::HouseLight] {
        let mut rt = states::focus_page(look.dark(), look.theme());
        paint(
            gpu,
            &mut rt,
            states::SIZE,
            &format!("states-focus-{}", look.tag()),
        );
    }
    for look in Look::ALL {
        for (more, suffix) in [(false, ""), (true, "-contrast-more")] {
            let mut rt = states::page(look.dark(), look.theme());
            if more {
                rt.set_system_increased_contrast(true);
            }
            let pixels = paint(
                gpu,
                &mut rt,
                states::SIZE,
                &format!("states-{}{suffix}", look.tag()),
            );
            states::assert_marks(&rt);
            let tokens = crate::ui::Tokens::resolve(&crate::ui::tokens::Inputs {
                theme: look.theme().copied(),
                increased_contrast: more,
                ..crate::ui::tokens::Inputs::system(look.dark())
            });
            states::assert_invalid_shows(&rt, &pixels, &tokens);
        }
    }
}
