//! Every step through the real window, and fixture renders of each.

use crate::num;
use rune::a11y::Action;
use rune::{Env, Key, Runtime};

use crate::test_support::drive::settle;
use crate::test_support::{SCALE, SIZE};

use super::*;
use crate::onboarding::{AgentSkill, Grant, KEEP_ALIVE, Permissions, Service};

fn skill(agent: &str, state: &str) -> AgentSkill {
    AgentSkill {
        agent: agent.to_owned(),
        detected: true,
        skill: Some(state.to_owned()),
        ..AgentSkill::default()
    }
}

/// The real window on `step`, as a first run with Claude Code and Codex
/// found and one permission granted would show it.
pub(super) fn window(step: Step) -> Runtime<Desk> {
    let mut desk = crate::test_support::settings_window();
    desk.connection.resources.images = Some(rune::ImageCache::new(std::sync::Arc::new(|| {})));
    desk.settings_open = false;
    desk.settings.theme = theme::find("midnight");
    let mut rt = crate::test_support::app(desk, SIZE, SCALE);
    rt.on_key = Some(Desk::key);
    rt.update(|d, tx| {
        d.open_onboarding();
        // The offline fixture has no CLI: drop what that answered.
        d.pump_onboarding(tx);
        let ob = &mut d.onboarding;
        ob.skills = Probe::Ready(vec![
            skill("claude", "installed"),
            skill("codex", "missing"),
        ]);
        ob.permissions = Probe::Ready(Permissions {
            responsible_path: Some("/Applications/phux Server.app".into()),
            services: vec![(Service::FullDiskAccess, Grant::Granted)],
            ..Permissions::default()
        });
        ob.bundle = Some("/Applications/phux Server.app".into());
        ob.step = step;
    });
    settle(&mut rt);
    rt
}

pub(super) fn has(rt: &Runtime<Desk>, key: &str) -> bool {
    rt.find(key).is_some()
}

/// These fixtures have a no-op image waker: virtual settle frames do not
/// wait for the decoder workers. Resolve pinned art before reading pixels.
fn prepare_snapshot(rt: &mut Runtime<Desk>) {
    for image in [
        rt.state.fox_image().expect("the onboarding fox"),
        rt.state.badge_image().expect("the onboarding badge"),
    ] {
        let [width, height] = image.wait().expect("pinned onboarding art decodes");
        assert!(width > 0 && height > 0);
        assert_eq!(image.pixels().size(), (width, height));
    }
    // Commit the resolved pixels even though this fixture's waker is inert.
    rt.update(|_, tx| tx.instant());
    rt.frame(0.0);
}

#[test]
fn onboarding_snapshots_wait_for_decoded_brand_art() {
    for step in [Step::Welcome, Step::Done] {
        let mut rt = house(step, (1100.0, 720.0), false, true, 1.0);
        prepare_snapshot(&mut rt);
        for image in [rt.state.fox_image(), rt.state.badge_image()] {
            let image = image.expect("the snapshot's pinned art");
            assert!(image.is_ready());
            assert!(image.error().is_none());
        }
    }
}

/// Painted, as `onboarding/<name>.png`, only under `RUNE_SNAP_DIR`.
pub(super) fn snap(rt: &mut Runtime<Desk>, name: &str) {
    if crate::test_support::snap::dir("onboarding").is_none() {
        return;
    }
    prepare_snapshot(rt);
    let (w, h) = (num::sat_u32(SIZE.0 * SCALE), num::sat_u32(SIZE.1 * SCALE));
    let gpu = crate::test_support::gpu();
    let mut renderer = rune::render::Renderer::new(&gpu.device, rune::render::OFFSCREEN_FORMAT);
    let pixels = crate::ui::offscreen(gpu, &mut renderer, rt, (w, h));
    crate::test_support::snap::png("onboarding", name, (w, h), &pixels);
}

fn has_all(rt: &Runtime<Desk>, keys: &[&str]) {
    for key in keys {
        assert!(has(rt, key), "{key}");
    }
}

#[test]
fn ui_cycle_onboarding() {
    use crate::test_support::drive::settle_ticks;
    let mut rt = window(Step::Welcome);
    let mut seen = Vec::new();
    for step in std::iter::successors(Some(Step::Welcome), |s| s.next(true)) {
        rt.update(|d, tx| {
            d.onboarding.step = step;
            tx.instant();
        });
        settle_ticks(&mut rt);
        assert!(has(&rt, &format!("onboarding-{}", step.id())), "{step:?}");
        seen.push(step.id());
    }
    assert_eq!(
        seen,
        ["welcome", "look", "agents", "migrate", "machines", "done"]
    );
    // Entering Machines normally reads SSH config. Start there in memory.
    for (skills, expected) in [
        (vec![skill("claude", "installed")], Step::Migrate),
        (vec![], Step::Agents),
    ] {
        rt.update(|d, tx| {
            d.onboarding.step = Step::Machines;
            d.onboarding.skills = Probe::Ready(skills);
            tx.instant();
        });
        settle_ticks(&mut rt);
        rt.key(crate::keys::plain(Key::Escape));
        settle_ticks(&mut rt);
        assert_eq!(rt.state.onboarding.step, expected);
        assert!(has(&rt, &format!("onboarding-{}", expected.id())));
    }
}

/// Every step renders its parts.
#[test]
fn onboarding_steps_visual_review_frames() {
    welcome_frame();
    look_frame();
    agents_frames();
    migrate_frames();
    done_frames();
    done_pair_frames();
    if KEEP_ALIVE {
        keep_alive_switch();
    }
}

fn welcome_frame() {
    let mut rt = window(Step::Welcome);
    assert!(has(&rt, "onboarding-continue") && has(&rt, "onboarding-skip"));
    assert!(rt.state.fox_image().is_some(), "the brand fox, not a glyph");
    assert!(!has(&rt, "onboarding-back"), "nothing to go back to");
    snap(&mut rt, "1-welcome");
}

fn look_frame() {
    let mut rt = window(Step::Look);
    has_all(
        &rt,
        &[
            "look-auto",
            "look-light",
            "look-dark",
            "look-sidebar",
            "look-theme-phux",
        ],
    );
    assert!(
        !has(&rt, "look-theme-catppuccin-latte"),
        "dark themes only on Dark"
    );
    snap(&mut rt, "2-look");
}

fn agents_frames() {
    let mut rt = window(Step::Agents);
    assert!(has(&rt, "onboarding-skill") && has(&rt, "onboarding-install"));
    assert!(has(&rt, "onboarding-shims") && has(&rt, "onboarding-shim"));
    assert_eq!(
        has(&rt, "onboarding-permissions"),
        PERMISSIONS,
        "macOS only"
    );
    snap(&mut rt, "3-agents");
    if PERMISSIONS {
        super::grant::tests::frames();
    }
}

fn migrate_frames() {
    let mut rt = window(Step::Migrate);
    has_all(
        &rt,
        &[
            "migrate-claude",
            "migrate-codex",
            "migrate-skip",
            "migrate-copy",
        ],
    );
    assert!(
        !has(&rt, "migrate-opencode"),
        "only agents that are installed"
    );
    snap(&mut rt, "4-migrate");
    let mut rt = window(Step::Migrate);
    rt.update(|d, _| d.onboarding.migrate = Migrate::Running("claude".into(), None));
    settle(&mut rt);
    assert!(has(&rt, "migrate-status") && has(&rt, "migrate-cancel"));
    assert!(has(&rt, "terminal"), "the agent's pane beside the step");
    assert_eq!(rt.state.modal(), None, "typing reaches the agent");
    snap(&mut rt, "4b-migrating");
}

fn done_frames() {
    let mut rt = window(Step::Done);
    has_all(
        &rt,
        &[
            "done-key-0",
            "done-key-1",
            "done-key-2",
            "onboarding-start",
            "pair-show",
        ],
    );
    assert_eq!(has(&rt, "onboarding-keep-alive"), KEEP_ALIVE, "Linux only");
    assert!(has(&rt, "done-agent-claude") && has(&rt, "done-agent-codex"));
    assert!(!has(&rt, "done-agent-opencode") && !has(&rt, "done-tour"));
    snap(&mut rt, "5-done");
    let mut rt = window(Step::Done);
    rt.update(|d, _| d.onboarding.skills = Probe::Ready(Vec::new()));
    settle(&mut rt);
    assert!(has(&rt, "done-tour"), "no agent: the tour, not a dead end");
    snap(&mut rt, "5c-done-no-agent");
    assert!(rt.accessibility_action("done-tour", Action::Click, None));
    settle(&mut rt);
    assert!(!rt.state.onboarding.open && rt.state.palette_open);
}

fn done_pair_frames() {
    // A fresh window: a second snap's renderer misses glyphs the first uploaded.
    let mut rt = window(Step::Done);
    rt.update(|d, _| d.pairing_fixture());
    for t in [3.0, 4.0, 5.0] {
        rt.frame(t);
    }
    rt.update(|_, tx| tx.scroll_into_view("pair-new"));
    for t in [6.0, 7.0] {
        rt.frame(t);
    }
    assert!(has(&rt, "pair-qr") && !has(&rt, "pair-devices"));
    snap(&mut rt, "5-done-pair");
    let mut rt = window(Step::Done);
    rt.update(|d, _| {
        d.settings_ui.pairing.code = Some(Err(
            "phux: error: pair: the server at /s has no remote listener bound, and this computer \
             has no private network address (no tailnet) for paired mode to bind"
                .to_owned(),
        ));
    });
    settle(&mut rt);
    rt.update(|_, tx| tx.scroll_into_view("pair-recheck"));
    settle(&mut rt);
    assert!(has(&rt, "pair-tailscale") && !has(&rt, "pair-allow"));
    snap(&mut rt, "5-done-pair-no-tailnet");
}

fn keep_alive_switch() {
    let mut rt = window(Step::Done);
    assert!(rt.state.onboarding.keep_alive, "on by default");
    assert!(rt.accessibility_action("onboarding-keep-alive", Action::Click, None));
    settle(&mut rt);
    assert!(!rt.state.onboarding.keep_alive, "the switch turns it off");
}

#[test]
fn picks_apply_to_the_window_and_keys_move_on() {
    let mut rt = window(Step::Look);
    assert!(rt.accessibility_action("look-light", Action::Click, None));
    rt.frame(3.0);
    assert!(
        rt.state.settings.theme.is_some_and(|t| !t.dark),
        "a light theme, live"
    );
    assert!(rt.accessibility_action("look-auto", Action::Click, None));
    rt.frame(3.5);
    assert_eq!(rt.state.settings.theme, None, "Auto follows the system");
    rt.key(crate::keys::plain(Key::Enter));
    rt.frame(4.0);
    assert_eq!(rt.state.onboarding.step, Step::Agents);
    rt.key(crate::keys::plain(Key::Escape));
    rt.frame(4.5);
    assert_eq!(rt.state.onboarding.step, Step::Look);
}

#[test]
fn start_using_phux_closes_it() {
    let mut rt = window(Step::Done);
    assert!(rt.accessibility_action("onboarding-start", Action::Click, None));
    settle(&mut rt);
    assert!(!rt.state.onboarding.open);
    assert!(!has(&rt, "onboarding"));
}

/// The glass slider steps and clamps.
#[test]
fn onboarding_glass_slider_visual_review_frames() {
    let mut rt = window(Step::Look);
    assert_eq!(
        has(&rt, "look-glass"),
        cfg!(target_os = "macos"),
        "macOS only"
    );
    rt.state.set_glass(250);
    assert_eq!(rt.state.settings.glass, 100, "clamped");
    rt.state.set_glass(0);
    if !cfg!(target_os = "macos") {
        assert_eq!(
            rt.state.glass(),
            0.0,
            "no glass without a transparent window"
        );
        return;
    }
    rt.frame(0.1);
    assert!(rt.accessibility_action("look-glass", Action::Focus, None));
    for key in [Key::Right, Key::Right] {
        rt.key(crate::keys::plain(key));
        rt.frame(0.2);
    }
    assert_eq!(rt.state.settings.glass, 10, "arrows step by 5");
    assert!((rt.state.glass() - 0.10).abs() < 1e-6);
    assert_eq!(
        rt.state.onboarding.step,
        Step::Look,
        "arrows don't change step"
    );
    rt.key(crate::keys::plain(Key::End));
    rt.frame(0.3);
    assert_eq!(rt.state.settings.glass, 100);
    snap(&mut rt, "2b-look-glass");
}

#[test]
fn skill_shows_installed_with_no_agent_found() {
    let mut rt = window(Step::Agents);
    rt.update(|d, _| {
        let undetected = |agent, state| AgentSkill {
            detected: false,
            ..skill(agent, state)
        };
        d.onboarding.skills = Probe::Ready(vec![
            undetected("claude", "missing"),
            undetected("codex", "up_to_date"),
        ]);
    });
    settle(&mut rt);
    assert!(
        !has(&rt, "onboarding-install"),
        "the shared skill is in place"
    );
}

/// The machines step offers ssh and tailnet hosts to tick.
#[test]
fn onboarding_machines_visual_review_frames() {
    let mut rt = window(Step::Machines);
    rt.update(|d, _| {
        let list = &mut d.machines;
        list.ssh.hosts = vec!["devbox".to_owned(), "mini".to_owned()];
        list.peers = vec![crate::machines::Peer {
            name: "nas".to_owned(),
            ssh_host: "nas.tail1.ts.net".to_owned(),
            online: true,
        }];
        list.hosts = vec![crate::machines::Host {
            name: "mini".to_owned(),
            ssh: Some("mini".to_owned()),
            ssh_only: false,
            paused: false,
        }];
    });
    settle(&mut rt);
    assert!(
        has(&rt, "onboarding-machine-devbox") && has(&rt, "onboarding-machine-nas.tail1.ts.net")
    );
    assert!(!has(&rt, "onboarding-machine-mini"), "already set up");
    assert!(
        !has(&rt, "onboarding-machines-set-up"),
        "nothing ticked yet"
    );
    assert!(rt.accessibility_action("onboarding-machine-devbox", Action::Click, None));
    settle(&mut rt);
    assert!(rt.state.machines.ssh.picked.contains("devbox"));
    assert!(has(&rt, "onboarding-machines-set-up"));
    snap(&mut rt, "4c-machines");
}

/// The largest chrome text scale the gallery checks (Rune `TextSize` max),
/// in percent.
const LARGEST: u8 = 140;

/// The house look in `dark`, at `size`, on `step`; increased contrast and
/// the text scale as asked.
fn house(step: Step, size: (f32, f32), dark: bool, more: bool, scale: f32) -> Runtime<Desk> {
    let mut desk = crate::test_support::settings_window();
    desk.set_text_scale(scale);
    desk.connection.resources.images = Some(rune::ImageCache::new(std::sync::Arc::new(|| {})));
    desk.settings_open = false;
    desk.settings.theme = None;
    let mut rt = crate::test_support::runtime(desk, crate::ui::view, size, Env::new(dark, 1.0));
    rt.on_key = Some(Desk::key);
    rt.set_srgb_blend(true);
    rt.set_system_increased_contrast(more);
    rt.update(|d, tx| {
        d.open_onboarding();
        d.pump_onboarding(tx);
        d.onboarding.skills = Probe::Ready(vec![
            skill("claude", "installed"),
            skill("codex", "missing"),
        ]);
        d.onboarding.step = step;
    });
    settle(&mut rt);
    rt
}

/// Each step in the house look's both modes, under increased contrast and
/// at the largest text, at the desktop and minimum window sizes. Onboarding
/// is a desktop window's; the phone has its own (iOS) flow.
#[test]
fn onboarding_modes_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    let steps = [
        Step::Welcome,
        Step::Look,
        Step::Agents,
        Step::Migrate,
        Step::Machines,
        Step::Done,
    ];
    let modes = [
        ("base", false, 1.0),
        ("contrast-more", true, 1.0),
        ("largest-text", false, f32::from(LARGEST) / 100.0),
    ];
    for (size, name) in [
        ((1100.0, 720.0), "desktop"),
        ((640.0, 360.0), "desktop-min"),
    ] {
        for dark in [false, true] {
            for (mode, more, scale) in modes {
                for step in steps {
                    let mut rt = house(step, size, dark, more, scale);
                    let tag = format!(
                        "mode-{name}-{}-{mode}-{}",
                        if dark { "dark" } else { "light" },
                        step.id()
                    );
                    assert!(has(&rt, &format!("onboarding-{}", step.id())), "{tag}");
                    prepare_snapshot(&mut rt);
                    let (w, h) = (num::sat_u32(size.0), num::sat_u32(size.1));
                    let pixels = crate::ui::offscreen_as_app(gpu, &mut rt, (w, h));
                    crate::test_support::snap::png("onboarding", &tag, (w, h), &pixels);
                }
            }
        }
    }
}

/// Every choice on the Look step is a focusable radio, and the step's
/// actions are kit buttons in the Tab order.
#[test]
fn look_choices_are_radios_and_actions_are_tab_stops() {
    let rt = window(Step::Look);
    for key in ["look-auto", "look-light", "look-dark", "look-theme-phux"] {
        assert!(crate::ui::element(&rt, key).focusable, "{key}");
    }
    let json = rt.accessibility_json().to_string();
    assert!(json.contains("\"radio-button\""), "radio roles");
    for key in ["onboarding-continue", "onboarding-back"] {
        assert!(crate::ui::element(&rt, key).focusable, "{key}");
    }
}

/// Continue stays in sight on a 1024×768 display, however long the step:
/// the step scrolls, the buttons under it don't.
#[test]
fn continue_is_in_sight_on_a_small_display() -> Result<(), String> {
    for step in [Step::Look, Step::Agents, Step::Machines] {
        let rt = house(step, (1024.0, 700.0), false, false, 1.0);
        let e = crate::ui::element(&rt, "onboarding-continue");
        if e.visible[3] < e.rect[3] - 0.5 || e.rect[3] <= 0.0 {
            return Err(format!("{step:?}: Continue is below the fold: {e:?}"));
        }
    }
    Ok(())
}

/// Traffic lights belong to the Mac: the appearance previews draw them
/// only there.
#[test]
fn appearance_previews_draw_traffic_lights_only_on_the_mac() -> Result<(), String> {
    let rt = house(Step::Look, (1024.0, 700.0), false, false, 1.0);
    if has(&rt, "preview-lights") != cfg!(target_os = "macos") {
        return Err("traffic lights off the Mac, or none on it".to_owned());
    }
    Ok(())
}

/// A mouse has only a vertical wheel: over the theme strip it must reach the
/// themes past the edge, or they can't be picked.
#[test]
fn a_vertical_wheel_scrolls_the_theme_strip() {
    let mut rt = window(Step::Look);
    let left = |rt: &Runtime<Desk>| crate::ui::element(rt, "look-theme-phux").rect[0];
    let strip = crate::ui::element(&rt, "look-themes").rect;
    let at = (strip[0] + strip[2] / 2.0, strip[1] + strip[3] / 2.0);
    let before = left(&rt);
    rt.wheel_xy(at.0, at.1, 0.0, -40.0);
    settle(&mut rt);
    let after = left(&rt);
    assert!(
        after < before - 1.0,
        "the strip stayed at {before}, {after}"
    );
}
