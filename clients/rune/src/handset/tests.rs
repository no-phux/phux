//! The shell drawn by the phone view under Rune's own host.

use rune::credentials::Credentials;

use super::shell;
use super::store::{Store, tests::issued};

fn store(name: &str) -> (Store, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("phux-handset-view-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    (
        Store::at(Some(dir.join("computers.json")), Credentials::memory()),
        dir,
    )
}

/// The welcome shell without opening the app's preferences through `launch`.
pub(super) fn welcome() -> rune::Runtime<crate::Desk> {
    use crate::mobile::{HostKind, Platform};

    let launch = crate::launch::Resolved::embedded(None);
    let mut desk = crate::Desk::with_preferences(&launch, None, rune::prefs::Prefs::memory());
    let target = phux_client_runtime::Target::uds("/nonexistent");
    desk.machines.current = Some(target.name.clone());
    let mut native = Platform::new(target, HostKind::Rune);
    let store = Store::at(None, Credentials::memory());
    native.handset = Some(Box::new(shell::Shell::new(store)));
    desk.native = Some(native);
    crate::test_support::app(desk.with_phone(true), (393.0, 852.0), 2.0)
}

/// `desk` under the hooks [`super::run`] registers, with its first frame
/// drawn. Nothing listens or polls, so only the host's own calls move it.
pub(crate) fn hosted(desk: crate::Desk) -> rune::Runtime<crate::Desk> {
    let spec = rune::AppSpec {
        setup: None,
        poll: None,
        ..crate::mobile::spec()
    };
    let app = rune::App::new(spec).init(move || desk);
    let mut rt = super::hooks(app).headless_runtime((393.0, 852.0), rune::Env::new(true, 2.0));
    rt.window_focus(true);
    rt.frame(0.0);
    rt
}

/// Android puts the app away: `onPause`, then `onStop`.
pub(crate) fn hide(rt: &mut rune::Runtime<crate::Desk>) {
    rt.window_focus(false);
    rt.set_live_visible(false);
}

#[test]
fn the_welcome_draws_in_place_of_the_terminal_with_no_saved_computer() {
    check_welcome(welcome());
}

fn check_welcome(mut rt: rune::Runtime<crate::Desk>) {
    rt.set_safe_area([47.0, 0.0, 34.0, 0.0]);
    crate::test_support::play(&mut rt, 0.2);
    for key in [
        "handset",
        "handset-welcome",
        "handset-command",
        "handset-paste",
    ] {
        assert!(rt.find(key).is_some(), "{key} is drawn");
    }
    assert!(rt.find("handset-close").is_none(), "nothing to go back to");
    assert!(rt.find("phone-screen").is_none(), "no terminal under it");
    let (body, _) = rt.presented("handset-body").unwrap();
    assert!(body[1] >= 47.0, "the body clears the safe area");
}

#[test]
fn change_computer_in_pane_actions_brings_the_list_up() {
    let (store, _dir) = store("actions");
    let open = store
        .save(&issued("mini.local"), Some("Studio mini"))
        .unwrap();
    store.open(&open.endpoint, false).unwrap();
    let mut rt = crate::test_support::app(shell::launch(store), (393.0, 852.0), 2.0);
    crate::test_support::play(&mut rt, 0.2);
    crate::test_support::drive::tap(&mut rt, "phone-more", 0.3);
    crate::test_support::play(&mut rt, 0.6);
    crate::test_support::drive::reveal(&mut rt, "phone-action-Machines");
    // No poll: the tap alone brings the list up.
    crate::test_support::drive::tap(&mut rt, "phone-action-Machines", 1.0);
    crate::test_support::play(&mut rt, 0.4);
    assert!(rt.find("handset-add").is_some(), "the computer list is up");
}

#[test]
fn asking_to_change_computer_brings_the_list_up_over_the_open_one() {
    let (store, dir) = store("list");
    let open = store
        .save(&issued("mini.local"), Some("Studio mini"))
        .unwrap();
    let other = store.save(&issued("laptop.local"), Some("Laptop")).unwrap();
    store.open(&open.endpoint, false).unwrap();
    let desk = shell::launch(store);
    let mut rt = crate::test_support::app(desk, (393.0, 852.0), 2.0);
    crate::test_support::play(&mut rt, 0.2);
    assert!(rt.find("handset").is_none(), "the open computer's terminal");

    rt.update(|desk, _| desk.toggle_machines());
    crate::test_support::play(&mut rt, 0.2);
    for key in [
        "handset-close".to_owned(),
        format!("handset-computer-{}", open.key_id),
        format!("handset-computer-{}", other.key_id),
        format!("handset-forget-{}", other.key_id),
        "handset-add".to_owned(),
    ] {
        assert!(rt.find(&key).is_some(), "{key} is drawn");
    }
    assert!(
        rt.find(&format!("handset-forget-{}", open.key_id))
            .is_none(),
        "the open computer can't be forgotten"
    );

    // Choosing the other swaps the Desk in place, the shell carried over.
    rt.update(|desk, tx| desk.handset_choose(&other.endpoint, tx));
    let shell = shell::showing(&rt.state);
    assert!(shell.is_none(), "its terminal is up");
    let carried = super::shell::shell(&rt.state).unwrap();
    assert_eq!(carried.current.as_deref(), Some(other.endpoint.as_str()));
    assert!(!rt.state.link.prefer_remembered, "a choice is not a resume");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn back_closes_the_list_over_the_open_computer_and_keys_stay_out_of_its_terminal() {
    use rune::{BackGestureEvent, Key};
    let (store, _dir) = store("back");
    let open = store
        .save(&issued("mini.local"), Some("Studio mini"))
        .unwrap();
    store.open(&open.endpoint, false).unwrap();
    let mut rt = crate::test_support::app(shell::launch(store), (393.0, 852.0), 2.0);
    rt.update(|desk, _| desk.toggle_machines());
    assert!(shell::showing(&rt.state).is_some());

    let mut typed = false;
    let letter = crate::keys::plain(Key::Text("a".into()));
    rt.update(|desk, tx| typed = super::back::key(desk, &letter, tx));
    assert!(typed, "the shell takes the key; the terminal never sees it");

    let mut consumed = false;
    rt.update(|desk, tx| consumed = super::back::back(desk, BackGestureEvent::Committed, tx));
    assert!(consumed, "Back closes the list");
    assert!(shell::showing(&rt.state).is_none(), "its terminal is up");
}

#[test]
fn back_cancels_add_and_forget_without_leaving_the_computer_list() {
    use crate::test_support::{assert_no_input, drive, play, terminal::Replica};
    use rune::BackGestureEvent::Committed;

    fn back(desk: &mut crate::Desk, tx: &mut rune::Tx) {
        assert!(super::back::back(desk, Committed, tx));
    }

    let mut rt = welcome();
    let replica = Replica::new(40, 20, 1);
    replica.show(&mut rt.state);
    let native = rt.state.native.as_mut().unwrap();
    let chooser = native.handset.as_mut().unwrap();
    chooser.computers = serde_json::from_value(serde_json::json!([
        {"endpoint": "quic://mini.local:8788", "key_id": "00"},
        {"endpoint": "quic://laptop.local:8788", "key_id": "01"}
    ]))
    .unwrap();
    let saved = chooser.computers.clone();
    chooser.current = Some(saved[0].endpoint.clone());
    play(&mut rt, 0.2);
    assert!(rt.find("handset-forget-00").is_none());
    let _ = replica.client.take_outbound();

    drive::tap(&mut rt, "handset-add", 0.3);
    play(&mut rt, 0.2);
    assert!(rt.find("handset-back").is_some());
    rt.update(back);
    play(&mut rt, 0.2);
    assert!(rt.find("handset-back").is_none());
    drive::tap(&mut rt, "handset-forget-01", 0.8);
    play(&mut rt, 0.2);
    assert!(rt.find("handset-forget-confirm").is_some());
    let chooser = shell::showing(&rt.state).unwrap();
    assert_eq!(chooser.forgetting.as_ref(), Some(&saved[1].endpoint));

    rt.update(back);
    play(&mut rt, 0.2);
    let chooser = shell::showing(&rt.state).unwrap();
    assert!(chooser.forgetting.is_none());
    assert_eq!(chooser.current.as_ref(), Some(&saved[0].endpoint));
    assert_eq!(chooser.computers, saved);
    assert!(rt.find("handset-forget-confirm").is_none());
    assert!(rt.find("handset-forget-01").is_some());
    assert!(rt.find("handset-add").is_some());
    assert_no_input(&replica.client);
}

#[test]
fn back_on_the_welcome_with_no_computer_leaves_the_app() {
    check_back(welcome());
}

#[test]
fn empty_store_launch_shows_welcome_and_allows_back() {
    crate::test_support::isolated_preferences(
        "handset::tests::empty_store_launch_shows_welcome_and_allows_back",
        || {
            let launch = || {
                let store = Store::at(None, Credentials::memory());
                crate::test_support::app(shell::launch(store), (393.0, 852.0), 2.0)
            };
            check_welcome(launch());
            check_back(launch());
        },
    );
}

fn check_back(mut rt: rune::Runtime<crate::Desk>) {
    use rune::{BackGestureEvent, Key};
    let mut consumed = true;
    rt.update(|desk, tx| consumed = super::back::back(desk, BackGestureEvent::Committed, tx));
    assert!(!consumed, "nothing to step back from");
    let escape = crate::keys::plain(Key::Escape);
    let mut taken = true;
    rt.update(|desk, tx| taken = super::back::key(desk, &escape, tx));
    assert!(
        !taken,
        "the Esc that follows goes unconsumed, so Android leaves"
    );
}

#[test]
fn look_around_first_opens_the_demo_and_exit_comes_back_to_pairing() {
    crate::test_support::isolated_preferences(
        "handset::tests::look_around_first_opens_the_demo_and_exit_comes_back_to_pairing",
        || {
            use crate::test_support::{drive::tap, play};
            let store = Store::at(None, Credentials::memory());
            let mut rt = crate::test_support::app(shell::launch(store), (393.0, 852.0), 2.0);
            play(&mut rt, 0.2);
            tap(&mut rt, "handset-demo", 0.3);
            play(&mut rt, 0.2);
            assert!(rt.state.demo(), "the demo host is open");
            let open = super::shell::shell(&rt.state).unwrap();
            assert!(!open.shown);
            assert_eq!(open.current.as_deref(), Some(crate::mobile::DEMO_ENDPOINT));
            assert!(open.computers.is_empty(), "nothing was saved");

            tap(&mut rt, "phone-demo-exit", 1.0);
            play(&mut rt, 0.2);
            assert!(shell::showing(&rt.state).is_some(), "pairing is up");
            assert!(rt.find("handset-paste").is_some());
            assert!(rt.find("handset-demo").is_none(), "the demo is still open");
            tap(&mut rt, "handset-close", 1.5);
            assert!(shell::showing(&rt.state).is_none(), "back to the demo");
        },
    );
}
