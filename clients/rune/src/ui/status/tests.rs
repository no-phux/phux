//! The window's words about itself, on a desktop and on the phone app.

use super::*;
use phux_client_runtime::control::Status;
use phux_protocol::ids::ResourceId;

/// `secs` of a window's frames, each committing what its poll tended.
fn frames(rt: &mut rune::Runtime<Desk>, secs: f64) {
    use crate::test_support::drive::TICK;
    for _ in 0..crate::num::sat_usize((secs / TICK).round()) {
        rt.update(|_, _| {});
        rt.frame(TICK);
    }
}

/// A launch says nothing for its first moment, then one message whose
/// title stays put as it says more: that it is slow, then what can be
/// done. The first terminal takes its place.
#[test]
fn startup_keeps_one_message_until_the_first_terminal_is_ready() {
    use crate::test_support::{drive, live, terminal::Replica};

    for (phone, size, sidebar) in [
        (false, (1100.0, 720.0), true),
        (false, (520.0, 360.0), false),
        (true, (320.0, 568.0), false),
    ] {
        let replica = Replica::new(80, 24, 1);
        let mut desk = replica.window().with_phone(phone);
        replica.show(&mut desk);
        desk.window_laid_out(size.into());
        desk.sidebar_open = sidebar;
        let shown = desk.connection.shown.take();
        let layout = desk.connection.layout.take();
        desk.connection.status = Status::Connecting;
        let mut rt = live::live(desk, size, rune::Env::new(true, 1.0));
        frames(&mut rt, 0.2);
        assert!(
            rt.find("placeholder").is_none(),
            "a wait that may end at once shows nothing"
        );
        frames(&mut rt, 0.4);
        let wait = drive::rect(&rt, "placeholder-title");
        assert_eq!(rt.find("workspace-loader").is_some(), !phone);
        let stage_key = if phone { "phone-stage" } else { "terminal" };
        let terminal = drive::rect(&rt, stage_key);
        assert!(rt.find("link-connecting").is_none());
        assert!(rt.find("phone-keyboard").is_none());
        assert!(rt.find("placeholder-detail").is_none());
        assert!(rt.find("placeholder-machines").is_none());

        rt.update(|d, _| d.connection.status = Status::Attached);
        frames(&mut rt, 3.0);
        assert_eq!(drive::rect(&rt, "placeholder-title"), wait);
        assert!(rt.find("placeholder-detail").is_some(), "slow says so");
        assert!(rt.find("placeholder-machines").is_none());

        rt.update(|d, _| d.connection.status = Status::Connecting);
        frames(&mut rt, 5.0);
        assert_eq!(drive::rect(&rt, "placeholder-title"), wait, "never moves");
        assert!(rt.find("placeholder-retry").is_some());
        assert!(rt.find("placeholder-machines").is_some());

        rt.update(move |d, _| {
            d.connection.status = Status::Attached;
            d.connection.shown = shown;
            d.connection.layout = layout;
        });
        frames(&mut rt, 0.5);
        assert!(rt.presented("placeholder-title").is_none());
        assert!(rt.presented("workspace-loader").is_none());
        assert_eq!(drive::rect(&rt, stage_key), terminal);
        assert!(
            rt.find(&crate::ui::element_keys::pane_card(&replica.terminal))
                .is_some()
        );
        assert!(rt.find("phone-keyboard").is_none());
    }
}

#[test]
fn settings_open_from_the_titlebar_with_or_without_the_sidebar() {
    use rune::accesskit::Action;

    for sidebar_open in [true, false] {
        let mut desk = crate::test_support::settings_window();
        desk.settings_open = false;
        desk.sidebar_open = sidebar_open;
        let mut rt = crate::test_support::runtime(
            desk,
            crate::ui::view,
            (1100.0, 720.0),
            rune::Env::new(false, 1.0),
        );
        rt.frame(0.0);
        assert!(rt.find("settings-button").is_some());
        assert!(rt.accessibility_action("settings-button", Action::Click, None));
        rt.frame(0.0);
        assert!(rt.state.settings_open);
        assert!(rt.find("settings-about").is_some());
    }
}

#[test]
fn a_hover_toolbar_shows_at_the_top_edge_and_hides_off_it() {
    let mut desk = crate::test_support::settings_window();
    desk.settings_open = false;
    desk.sidebar_open = false;
    desk.settings.title_bar = phux_config_core::rune::TitleBar::Hover;
    let env = rune::Env::new(false, 1.0);
    let mut rt = crate::test_support::runtime(desk, crate::ui::view, (1100.0, 720.0), env);
    let at = |rt: &mut rune::Runtime<Desk>, y| {
        rt.pointer_move(600.0, y);
        // The hover lands in one frame; the strip grows in the next.
        rt.frame(0.0);
        rt.frame(1.0);
        rt.find("settings-button").is_some()
    };
    rt.frame(0.0);
    assert!(
        rt.find("settings-button").is_none(),
        "hidden until the edge"
    );
    assert!(at(&mut rt, 2.0));
    assert!(at(&mut rt, 30.0), "the shown toolbar keeps the pointer");
    assert!(!at(&mut rt, 400.0));
}

#[test]
fn a_remote_servers_update_happens_on_that_machine() {
    let behind = Standing::Incompatible("server requires 12.x; update the phux server".to_owned());
    assert!(updates_can_fix(&behind, false));
    assert!(!updates_can_fix(&behind, true));
    assert!(
        words(&behind, "mini", true)
            .1
            .contains("`phux update` on mini")
    );
    assert!(!words(&behind, "here", false).1.contains("`phux update`"));
    // The app is this computer's to update, wherever the server is.
    let ahead = Standing::Incompatible("update the phux app/client".to_owned());
    assert!(updates_can_fix(&ahead, true));
}

/// A terminal named only by its address, as before a topology arrives.
fn bare(id: &ResourceId) -> String {
    id.to_string()
}

#[test]
fn a_held_tab_close_counts_its_panes() {
    let close = |n| Pending::CloseTab((0..n).map(ResourceId::local).collect());
    let one = question(&close(1), false, &bare);
    assert_eq!(one.title, "Close this tab?");
    assert_eq!(one.body.as_deref(), Some("Anything running in it ends."));
    let three = question(&close(3), false, &bare);
    assert_eq!(three.title, "Close this tab and its 3 panes?");
    assert_eq!(
        three.body.as_deref(),
        Some("Anything running in them ends.")
    );
}

/// A tab named `build` whose panes run `cargo test`, an idle `zsh`, and
/// four more programs.
struct Build;

impl Names for Build {
    fn pane(&self, id: &ResourceId) -> String {
        id.to_string()
    }
    fn tab(&self, _: &[ResourceId]) -> Option<String> {
        Some("build".to_owned())
    }
    fn running(&self, pane: &ResourceId) -> Option<String> {
        let programs = ["cargo test", "zsh", "vim", "htop", "tail -f log", "watch"];
        let n = pane.to_string()[1..].parse::<usize>().expect("an address");
        // The idle shell is vouched idle at its prompt: nothing runs.
        (n != 1).then(|| programs[n].to_owned())
    }
}

#[test]
fn close_tab_question_names_tab_and_running_programs() {
    let two = Pending::CloseTab(vec![ResourceId::local(0), ResourceId::local(1)]);
    let asked = question(&two, false, &Build);
    assert_eq!(asked.title, "Close 'build'?");
    let body = asked.body.expect("what ends");
    assert_eq!(body, "Running: cargo test. It ends when the tab closes.");
    assert!(!body.contains("zsh"), "{body}");
    let all = Pending::CloseTab((0..6).map(ResourceId::local).collect());
    let body = question(&all, false, &Build).body.expect("what ends");
    assert_eq!(
        body,
        "Running: cargo test, vim, htop +2 more. They end when the tab closes."
    );
}

/// A server that keeps closed panes for Undo's minute.
struct Held;

impl Names for Held {
    fn pane(&self, id: &ResourceId) -> String {
        format!("top ({id})")
    }
    fn undo_secs(&self, _: &[ResourceId]) -> Option<u32> {
        Some(60)
    }
}

/// A close Undo can take back says so rather than that its program ends.
#[test]
fn an_undoable_close_says_it_can_be_undone() {
    let keeps = "Its program keeps running for a minute, so you can undo this.";
    let close = question(&Pending::Close(ResourceId::local(4)), true, &Held);
    assert_eq!(close.body.as_deref(), Some(keeps));
    let tab = question(&Pending::CloseTab(vec![ResourceId::local(4)]), true, &Held);
    assert_eq!(tab.body.as_deref(), Some(keeps));
    let others = Pending::ClosePanes(vec![ResourceId::local(1), ResourceId::local(2)]);
    assert_eq!(
        question(&others, true, &Held).body.as_deref(),
        Some("Their programs keep running for a minute, so you can undo this.")
    );
}

/// The phone app, paired with a computer called `mini`.
fn phone() -> Desk {
    let configuration = serde_json::json!({"endpoint": "quic://localhost:8788", "name": "mini"});
    crate::mobile::state(serde_json::from_value(configuration).expect("a configuration"))
        .expect("a loopback host needs no pairing")
}

#[test]
fn a_touch_confirmation_names_no_key() {
    let paste = Pending::Paste(ResourceId::local(1), "a\nb".to_owned());
    let session = Pending::CloseSession(
        phux_protocol::ids::SessionKey::new([1; 16]).expect("a key"),
        "work".to_owned(),
    );
    let asks = [
        (paste, "Paste"),
        (Pending::Close(ResourceId::local(1)), "Close"),
        (Pending::CloseTab(vec![ResourceId::local(1)]), "Close"),
        (
            Pending::CloseTab(vec![ResourceId::local(1), ResourceId::local(2)]),
            "Close",
        ),
        (session, "Close session"),
    ];
    for (pending, verb) in asks {
        // The word alone: a keyboard's key is its own keycap beside it.
        assert_eq!(question(&pending, true, &bare).verb, verb);
        assert_eq!(question(&pending, false, &bare).verb, verb);
        assert_eq!(super::confirm::keys(&pending), ("return", "escape"));
        assert_eq!(
            question(&pending, true, &bare),
            question(&pending, false, &bare)
        );
    }
}

fn confirming(size: (f32, f32)) -> rune::Runtime<Desk> {
    let mut desk = crate::test_support::settings_window();
    desk.settings_open = false;
    desk.pending = Some(Pending::Close(ResourceId::local(1)));
    let env = rune::Env::new(false, 1.0);
    let mut rt = crate::test_support::runtime(desk, crate::ui::view, size, env);
    rt.frame(0.0);
    rt
}

/// Each button's key draws as a glyph of its own beside its word, never
/// spelt into it.
#[test]
fn a_desktop_confirmation_shows_its_keys_as_keycaps() {
    let rt = confirming((900.0, 600.0));
    let texts: Vec<String> = (rt.elements().iter())
        .filter_map(|e| e.text.clone())
        .collect();
    assert!(texts.iter().any(|t| t == "Close"), "{texts:?}");
    assert!(
        texts
            .iter()
            .all(|t| !t.contains("(Return)") && !t.contains("(Esc)")),
        "{texts:?}"
    );
    let cap = if cfg!(target_os = "macos") {
        "↩"
    } else {
        "Return"
    };
    assert!(texts.iter().any(|t| t == cap), "{texts:?}");
}

/// On a desktop the question is a sheet over a scrim covering the stage,
/// so no terminal text shows beside its words; the sheet is centred on
/// the stage, narrower than it.
#[test]
fn a_desktop_confirmation_is_a_sheet_over_the_stage() {
    let rt = confirming((1100.0, 700.0));
    let drawn = |key: &str| rt.presented(key).expect(key).0;
    let (stage, scrim, sheet) = (drawn("stage"), drawn("confirm-scrim"), drawn("confirm-bar"));
    assert_eq!(scrim, stage, "the scrim covers the whole stage");
    let centre = |r: [f32; 4]| r[0] + r[2] / 2.0;
    assert!(
        (centre(sheet) - centre(stage)).abs() < 1.0,
        "{sheet:?} in {stage:?}"
    );
    assert!(sheet[2] < stage[2], "a sheet, not a strip: {sheet:?}");
    // It hangs from the stage's top edge as tall as its words and buttons,
    // never stretched down over the panes.
    assert!((sheet[1] - stage[1]).abs() < 1.0, "{sheet:?} in {stage:?}");
    assert!(sheet[3] < stage[3] / 3.0, "hugs its content: {sheet:?}");
}

#[test]
fn the_phone_app_speaks_of_its_computer_and_of_no_command() {
    crate::test_support::isolated_preferences(
        "ui::status::tests::the_phone_app_speaks_of_its_computer_and_of_no_command",
        || {
            let mut desk = phone();
            let hint = "Check that Tailscale is on and mini is awake.".to_owned();
            assert_eq!(
                said(&desk, &Standing::Unreachable(hint.clone())),
                ("Can't reach mini".to_owned(), hint)
            );
            assert_eq!(
                said(&desk, &Standing::Connecting(String::new())),
                ("Connecting to mini…".to_owned(), String::new())
            );
            let behind =
                Standing::Incompatible("server requires 12.x; update the phux server".to_owned());
            let (title, detail) = said(&desk, &behind);
            assert_eq!(title, "Update phux on mini");
            assert!(!detail.contains('`'), "{detail}");
            // What a desktop says the same way stays as it is.
            assert_eq!(said(&desk, &Standing::NoSessions).0, "No sessions");
            // Refused: the title says why nothing will retry.
            desk.connection.error =
                Some("mini refused the pairing token (unauthorized)".to_owned());
            let refused = desk.standing();
            assert!(matches!(&refused, Standing::Unreachable(why) if why.ends_with("Pair again.")));
            assert_eq!(said(&desk, &refused).0, "No longer paired");
            assert!(phone::repairs(&desk, &refused));
            assert!(!phone::repairs(&desk, &Standing::Closed(String::new())));
            // A desktop keeps its own words for all of it.
            let desktop = crate::test_support::settings_window();
            assert_eq!(said(&desktop, &refused).0, "Can't reach phux");
            assert!(!phone::repairs(&desktop, &refused));
        },
    );
}

#[test]
fn a_narrow_window_folds_the_sidebar_and_the_toggle_peeks() {
    use phux_protocol::wire::frame::FrameKind;
    use rune::accesskit::Action;

    let width = |rt: &rune::Runtime<Desk>| rt.presented("sidebar-host").expect("host").0[2];
    let (client, mut rt) = crate::test_support::input_fixture();
    rt.state.sidebar_open = true;
    // The smallest window the desktop allows, so the fold is reachable.
    rt.set_viewport((crate::DESKTOP_MIN_SIZE.0, 700.0), 1.0);
    crate::test_support::drive::settle(&mut rt);
    assert!(rt.state.sidebar_narrow());
    assert_eq!(width(&rt), 0.0);
    assert!(!rt.accessibility_action("machine-switch", Action::Focus, None));
    let stage = rt.presented("stage").unwrap().0;
    let toggle = rt.presented("sidebar-toggle").unwrap().0;
    let shown = rt.state.connection.shown.as_ref().unwrap().resource.clone();
    let area = rt.state.pane_area(&shown).unwrap();
    let _ = client.take_outbound();
    let (x, y) = rt.find("sidebar-toggle").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    crate::test_support::drive::settle(&mut rt);
    assert!(width(&rt) > 0.0, "the toggle peeks");
    assert_eq!(rt.presented("stage").unwrap().0, stage);
    assert_eq!(rt.presented("sidebar-toggle").unwrap().0, toggle);
    assert_eq!(rt.state.pane_area(&shown), Some(area));
    let (x, y) = rt.find("machine-switch").unwrap();
    assert!(
        rt.element_at(x, y)
            .unwrap()
            .path()
            .contains("machine-switch")
    );
    assert!(!crate::ui::element(&rt, "machine-switch").focused);
    rt.key(crate::keys::plain(rune::Key::Escape));
    crate::test_support::drive::settle(&mut rt);
    assert_eq!(width(&rt), 0.0, "Escape works after a pointer-opened peek");
    assert!(rt.accessibility_action("sidebar-toggle", Action::Click, None));
    crate::test_support::drive::settle(&mut rt);
    rt.update(|_, tx| tx.focus("machine-switch", true));
    crate::test_support::drive::settle(&mut rt);
    assert!(crate::ui::element(&rt, "machine-switch").focused);
    rt.key(crate::keys::plain(rune::Key::Escape));
    crate::test_support::drive::settle(&mut rt);
    assert_eq!(width(&rt), 0.0);
    assert_eq!(rt.presented("stage").unwrap().0, stage);
    assert!(!client.take_outbound().iter().any(|bytes| matches!(
        phux_wire_fixtures::decode_one(bytes),
        FrameKind::ResizeTerminal { .. } | FrameKind::InputKey { .. },
    )));
    // A peek is not a preference: a wide window still shows the sidebar.
    assert!(rt.state.sidebar_open);
    rt.state.window_laid_out([1100.0, 720.0]);
    assert!(!rt.state.sidebar_peek && rt.state.sidebar_shown());
}

#[test]
fn hidden_and_hover_chrome_keep_terminals_below_native_buttons() {
    use phux_config_core::rune::TitleBar;

    let rects = crate::DESKTOP_CHROME.traffic_light_rects().unwrap();
    let caption_bottom = rects[0][1] + rects[0][3];
    for zoom in [80, 100, 140, 200] {
        for mode in [TitleBar::Shown, TitleBar::Hidden, TitleBar::Hover] {
            let (_, mut rt) = crate::test_support::input_fixture();
            rt.set_titlebar_inset(crate::DESKTOP_CHROME.titlebar_inset());
            rt.update(|d, _| {
                d.sidebar_open = false;
                d.settings.title_bar = mode;
                d.set_interface_size(Some(zoom));
            });
            crate::test_support::drive::settle(&mut rt);
            let stage_top = rt.presented("stage").unwrap().0[1] * rt.zoom();
            assert!(stage_top >= caption_bottom - 0.01, "{mode:?} at {zoom}%");
            rt.set_titlebar_inset(0.0);
            crate::test_support::drive::settle(&mut rt);
            if mode == TitleBar::Hover {
                assert_eq!(rt.presented("stage").unwrap().0[1], 0.0);
            }
        }
    }
}

#[test]
fn a_session_a_restart_ended_offers_to_restore_it() {
    assert_eq!(
        words(&Standing::Ended(1), "here", false).1,
        "This session's pane stopped when phux restarted on here. Restore starts it again."
    );
    assert!(
        words(&Standing::Ended(3), "here", false)
            .1
            .contains("3 panes")
    );
    assert!(remedy(&Standing::Ended(2), false).is_some());
}

#[test]
fn a_missing_cli_is_installed_from_the_window_and_a_failure_says_why() {
    assert_eq!(
        words(&Standing::NoCli(None), "here", false).0,
        "phux isn't installed"
    );
    assert!(remedy(&Standing::NoCli(None), false).is_some());
    let failed = words(
        &Standing::NoCli(Some("no release".to_owned())),
        "here",
        false,
    );
    assert!(failed.1.contains("no release"), "{failed:?}");
    assert!(remedy(&Standing::Installing, false).is_none());
}

/// A prompt that ends a terminal or hands it the clipboard names it the
/// way the sidebar does, beside its address.
#[test]
fn a_held_close_names_the_terminal() {
    let named = |id: &ResourceId| format!("build ({id})");
    let close = Pending::Close(ResourceId::local(4));
    let asked = question(&close, false, &named);
    assert_eq!(asked.title, "Close build (@4)?");
    assert_eq!(asked.body.as_deref(), Some("Anything running in it ends."));
    let read = Pending::ClipboardRead(
        ResourceId::local(4),
        phux_client_core::engine::ClipboardSelection::Clipboard,
    );
    assert!(
        question(&read, true, &named)
            .title
            .starts_with("build (@4) wants")
    );
}

/// The whole link is laid out, its site outside the box that scrolls, and
/// the bar stays inside the window however long the link is.
#[test]
fn a_held_link_shows_its_site_and_stays_on_screen() {
    let mut desk = crate::test_support::settings_window();
    desk.settings_open = false;
    let long = format!("https://id.example/{}", "x".repeat(8000));
    desk.hold_link_for_test(&long);
    let env = rune::Env::new(false, 1.0);
    let mut rt = crate::test_support::runtime(desk, crate::ui::view, (800.0, 600.0), env);
    rt.frame(0.0);
    let drawn = |key: &str| rt.presented(key).expect(key).0;
    let (bar, site, link) = (
        drawn("confirm-bar"),
        drawn("open-url-site"),
        drawn("open-url-link"),
    );
    let bottom = |rect: [f32; 4]| rect[1] + rect[3];
    assert!(bottom(bar) <= 600.0, "{bar:?}");
    assert!(site[1] >= bar[1] && bottom(site) <= bottom(bar), "{site:?}");
    assert!(
        link[2] <= bar[2] && link[3] > bar[3],
        "wrapped, and scrolls: {link:?}"
    );
    assert!(rt.find("confirm-ok").is_some() && rt.find("confirm-cancel").is_some());
}
