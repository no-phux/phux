//! The window's words about itself, with and without the phone app's own.

use super::*;
use phux_client_runtime::control::Status;
use phux_protocol::ids::ResourceId;

mod undo;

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

    let size = (320.0, 568.0);
    let replica = Replica::new(80, 24, 1);
    let mut desk = replica.window();
    replica.show(&mut desk);
    desk.window_laid_out(size.into());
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
    assert!(rt.find("workspace-loader").is_none());
    let stage_key = "phone-stage";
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

/// What a 2.0 server answers this app, word for word.
const NEWER_SERVER: &str = "incompatible protocol: client offered 1.4.0, server requires 2.x; \
                            update phux there; a program started before an update keeps the old \
                            version until it is started again";

#[test]
fn a_remote_servers_update_happens_on_that_machine() {
    let behind = Standing::Incompatible("server requires 0.9.x; update the phux server".to_owned());
    assert!(
        words(&behind, "mini", true)
            .1
            .contains("`phux update` on mini")
    );
    assert!(!words(&behind, "here", false).1.contains("`phux update`"));
    // The app is this computer's to update, wherever the server is.
    for newer in [NEWER_SERVER, "update the phux app/client"] {
        let ahead = Standing::Incompatible(newer.to_owned());
        let (title, detail) = words(&ahead, "mini", true);
        assert_eq!(title, "Update Phux");
        assert!(detail.contains("sessions are safe"), "{detail}");
    }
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
        assert_eq!(
            question(&pending, true, &bare),
            question(&pending, false, &bare)
        );
    }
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
                Standing::Incompatible("server requires 0.9.x; update the phux server".to_owned());
            let (title, detail) = said(&desk, &behind);
            assert_eq!(title, "Update phux on mini");
            assert!(!detail.contains('`'), "{detail}");
            // What needs no other words stays as it is.
            assert_eq!(said(&desk, &Standing::NoSessions).0, "No sessions");
            // Refused: the title says why nothing will retry.
            desk.connection.error =
                Some("mini refused this device's credential (unauthorized)".to_owned());
            let refused = desk.standing();
            assert!(matches!(&refused, Standing::Unreachable(why) if why.ends_with("Pair again.")));
            assert_eq!(said(&desk, &refused).0, "No longer paired");
            assert!(phone::repairs(&desk, &refused));
            assert!(!phone::repairs(&desk, &Standing::Closed(String::new())));
            // A window without the app's host keeps its own words.
            let window = crate::test_support::settings_window();
            assert_eq!(said(&window, &refused).0, "Can't reach phux");
            assert!(!phone::repairs(&window, &refused));
        },
    );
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
    assert!(remedy(&Standing::Ended(2)).is_some());
}

#[test]
fn a_missing_cli_is_installed_from_the_window_and_a_failure_says_why() {
    assert_eq!(
        words(&Standing::NoCli(None), "here", false).0,
        "phux isn't installed"
    );
    assert!(remedy(&Standing::NoCli(None)).is_some());
    let failed = words(
        &Standing::NoCli(Some("no release".to_owned())),
        "here",
        false,
    );
    assert!(failed.1.contains("no release"), "{failed:?}");
    assert!(remedy(&Standing::Installing).is_none());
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

#[test]
fn confirming_an_end_is_the_danger_button() {
    use super::confirm::destructive;
    let key = phux_protocol::ids::SessionKey::new([1; 16]).expect("a key");
    assert!(destructive(&Pending::Close(ResourceId::local(1))));
    assert!(destructive(&Pending::CloseTab(vec![ResourceId::local(1)])));
    assert!(destructive(&Pending::CloseSession(key, "work".to_owned())));
    assert!(!destructive(&Pending::Paste(
        ResourceId::local(1),
        "a\nb".to_owned()
    )));
}
