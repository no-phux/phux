//! The OpenCode timeline on the desktop-hosted phone (`--phone`): listed on
//! Sessions, opened read-only, following its real connection, and never
//! given a writer.
//!
//! The peer is a desktop window, not the native iOS host: `native` stays
//! `None` here and the phone form is Rune's. That distinction is what the
//! feature gate reads (`view::drawn`).
//!
//! The visual frames are the same fixture on a build before and after the
//! phone follows a timeline: with no OpenCode row, they are the unchanged
//! Sessions page and the original terminal; with the row, they are the real
//! row tap, the live transcript through the test's existing live lanes, and
//! the return to that terminal. No timeline is invented for the old build.

use std::sync::mpsc::{Receiver, Sender};

use opencode_kit::client::{Incoming, Write};
use opencode_kit::model::{Attachment, Pending, SessionInfo as AgentInfo};
use phux_client_core::layout::{LayoutNode, SplitDir};
use rune::{Key, KeyEvent, Mods, TextEdit};
use session_view::TimelineHost as _;
use session_view::composer::ComposerHost as _;
use session_view::dock::DockHost as _;

use super::*;
use crate::desk::phone::Soft;
use crate::features::opencode::compose;
use crate::test_support::PHONE;

mod scenes;

/// A session title long enough to wrap and truncate on a phone, used both
/// by the phux topology (Sessions) and by OpenCode's own info (the pane).
const TITLE: &str =
    "Investigate reconnect behavior and timeline scrollback in the OpenCode session";

/// A phone window on `replica` with the lab as `lab` says, its first
/// terminal on screen, and every agent in `more` listed beside the fixture
/// session. `native` puts the native iOS host on it instead of Rune's.
fn phone_window_on(
    replica: Replica,
    lab: bool,
    native: bool,
    more: &[(ResourceId, &str, &str)],
) -> (Replica, Runtime<Desk>) {
    phone_window_full(replica, lab, native, more, PHONE, true, None)
}

/// [`phone_window_on`] at `size`, in dark or light type, with the phone's
/// content size `large` when it is set.
fn phone_window_full(
    replica: Replica,
    lab: bool,
    native: bool,
    more: &[(ResourceId, &str, &str)],
    size: (f32, f32),
    dark: bool,
    large: Option<&str>,
) -> (Replica, Runtime<Desk>) {
    let mut agents = vec![(agent(), "opencode", NATIVE)];
    agents.extend_from_slice(more);
    list_agents_titled(&replica.client, &replica.terminal, &agents, TITLE);
    let mut desk = replica.window().with_phone(true);
    desk.settings_open = false;
    replica.show(&mut desk);
    if native {
        desk.native = Some(crate::mobile::Platform::test());
    }
    if lab {
        desk.labs.flags.insert(OPENCODE_TIMELINE.to_owned(), true);
    }
    if let Some(large) = large {
        assert!(desk.set_accessibility(false, large));
    }
    if !dark {
        desk.settings.theme = crate::theme::find("phux-light");
    }
    let mut rt =
        crate::test_support::runtime(desk, crate::ui::view, size, rune::Env::new(dark, SCALE));
    rt.on_key = Some(Desk::key);
    settle(&mut rt);
    (replica, rt)
}

fn phone_window(lab: bool) -> (Replica, Runtime<Desk>) {
    phone_window_on(endpoint_server(), lab, false, &[])
}

/// The phone showing the OpenCode pane with the endpoint connected to a
/// test's lanes.
fn phone_timeline() -> (Replica, Runtime<Desk>, Receiver<Write>, Sender<Incoming>) {
    let (replica, mut rt) = phone_window(true);
    rt.update(|d, _| d.show(&agent(), "work"));
    settle(&mut rt);
    let (writes, said) = rt
        .state
        .features
        .opencode
        .live
        .plug(&agent(), "http://127.0.0.1:9");
    settle(&mut rt);
    (replica, rt, writes, said)
}

fn phone_row() -> String {
    format!("phone-session-pane-{}", agent())
}

/// The point on the fixture agent's Sessions row, when it is listed: the
/// old build has no such row and must not be shown one.
fn agent_row(rt: &Runtime<Desk>) -> Option<(f32, f32)> {
    rt.find(&phone_row())
}

fn tap(rt: &mut Runtime<Desk>, at: (f32, f32)) {
    rt.pointer_down(at.0, at.1);
    rt.pointer_up(at.0, at.1);
    settle(rt);
}

fn sessions(rt: &mut Runtime<Desk>) {
    rt.update(|d, _| d.open_phone_sessions());
    settle(rt);
}

/// Press the fixture agent's real Sessions row. False without one.
fn open_from_sessions(rt: &mut Runtime<Desk>) -> bool {
    sessions(rt);
    let Some(at) = agent_row(rt) else {
        return false;
    };
    tap(rt, at);
    true
}

/// Focus the real Sessions search field and draw its keyboard, then type
/// `query` through the phone's own soft keys.
fn search(rt: &mut Runtime<Desk>, query: &str) {
    let at = rt.find("phone-session-query").expect("the search field");
    tap(rt, at);
    assert!(
        rt.state
            .phone
            .as_ref()
            .is_some_and(|phone| phone.query.focused),
        "the search field takes focus"
    );
    assert!(rt.state.phone_keyboard_visible());
    assert!(rt.find("phone-keyboard").is_some(), "the keyboard is drawn");
    for c in query.chars() {
        rt.update(|d, tx| d.soft(&Soft::Char(c), tx));
    }
    settle(rt);
}

fn plug(rt: &mut Runtime<Desk>) -> (Receiver<Write>, Sender<Incoming>) {
    let lanes = rt
        .state
        .features
        .opencode
        .live
        .plug(&agent(), "http://127.0.0.1:9");
    settle(rt);
    lanes
}

/// OpenCode's own info names the session: the pane's title comes from this,
/// not from the phux topology.
fn session_info(rt: &mut Runtime<Desk>, said: &Sender<Incoming>) {
    said.send(Incoming::Info(AgentInfo {
        id: NATIVE.to_owned(),
        title: TITLE.to_owned(),
        ..AgentInfo::default()
    }))
    .expect("the session info");
    settle(rt);
}

/// session-view's own fixture transcript, through the real live connection.
fn transcript(rt: &mut Runtime<Desk>, said: &Sender<Incoming>) {
    let fixture = session_view::fixture::transcript(1_700_000_000_000, false);
    said.send(Incoming::Messages {
        session: NATIVE.to_owned(),
        messages: fixture.messages,
    })
    .expect("the fixture transcript");
    settle(rt);
}

#[test]
fn a_phone_opens_the_timeline_from_its_sessions_row() {
    let (_replica, mut rt) = phone_window(true);
    assert!(
        rt.state.addressable().iter().any(|r| r.id == agent()),
        "the lab lets the phone list the OpenCode session"
    );

    assert!(open_from_sessions(&mut rt), "the OpenCode row is listed");

    let desk = &rt.state;
    assert_eq!(desk.shown_resource(), Some(&agent()));
    assert!(
        desk.connection
            .shown
            .as_ref()
            .expect("shown")
            .view
            .is_none(),
        "a drawn timeline has no terminal view"
    );
    assert!(crate::features::opencode::shows(desk, &agent()));
    assert!(desk.is_document(&agent()));
    assert!(!compose::writable(desk, &agent()));
    assert!(!crate::features::opencode::owns_keys(desk));
    assert!(rt.find("prompt").is_none(), "no composer on a phone");
    assert!(
        !texts(&rt).contains("Opening phux"),
        "a drawn timeline is a picture, not a wait: {}",
        texts(&rt)
    );
    assert!(
        rt.find("opencode-open-terminal").is_some(),
        "the parent terminal stays one touch away"
    );
}

#[test]
fn a_phone_follows_the_real_connection_read_only() {
    let (replica, mut rt) = phone_window(true);
    assert!(open_from_sessions(&mut rt), "the OpenCode row is listed");
    assert_eq!(rt.state.shown_resource(), Some(&agent()));

    let (_writes, said) = plug(&mut rt);
    session_info(&mut rt, &said);
    transcript(&mut rt, &said);
    assert_eq!(
        rt.state
            .features
            .opencode
            .titles
            .get(NATIVE)
            .map(String::as_str),
        Some(TITLE),
        "OpenCode's own info names the session"
    );
    assert!(
        texts(&rt).contains("Can another Rune app render an OpenCode session"),
        "the transcript came through the live connection: {}",
        texts(&rt)
    );
    assert!(
        texts(&rt).contains("Read-only"),
        "the live pane says it is read-only: {}",
        texts(&rt)
    );
    assert!(
        rt.find("opencode-phone-header").is_some(),
        "the phone's sticky read-only header is drawn"
    );

    // Typing and pasting on the phone belong to no terminal view.
    rt.key(KeyEvent {
        key: Key::Text("x".into()),
        mods: Mods::default(),
    });
    rt.paste(" and a paste");
    settle(&mut rt);
    crate::test_support::no_terminal_input(&rt.state);
    assert!(
        replica.client.take_outbound().is_empty(),
        "the phone typed nothing at the server"
    );
}

#[test]
fn a_phone_has_no_writer_even_with_the_endpoint() {
    let (_replica, mut rt, writes, _said) = phone_timeline();
    // Force the activation a desktop pane would have: the shared write
    // interface must still refuse it.
    rt.update(|d, _| d.features.opencode.front = Some(agent()));
    assert!(!compose::writable(&rt.state, &agent()));
    assert!(
        rt.state.features.opencode.live.writer(&agent()).is_some(),
        "the connection holds a lane; the phone must not expose it"
    );

    rt.update(|d, tx| {
        *d.composer_edit_mut() = TextEdit::new("never sent");
        d.composer_send(tx);
        d.composer_stop(tx);
    });
    rt.update(|d, _| {
        d.features
            .opencode
            .compose
            .pending
            .push(Pending::Permission {
                id: "per_phone".to_owned(),
                session: NATIVE.to_owned(),
                action: "bash".to_owned(),
                resources: vec!["true".to_owned()],
                message: String::new(),
                input: Vec::new(),
                can_save: false,
                required: false,
            });
        d.dock_reply_permission("per_phone", "once");
    });
    assert!(
        rt.state.dock_pending(NATIVE).is_empty(),
        "a phone exposes no dock requests"
    );
    rt.update(|d, tx| d.focus_composer(tx));
    assert!(
        !rt.state.composer_edit().focused,
        "a phone focuses no draft"
    );
    let note = Attachment {
        mime: "text/plain".to_owned(),
        name: "phone.txt".to_owned(),
        bytes: b"not attached".to_vec().into(),
        media: None,
    };
    assert!(!rt.state.composer_paste_attachment(note));
    settle(&mut rt);

    assert!(
        writes.try_iter().next().is_none(),
        "no prompt, Stop, permission or attachment reached the connection"
    );
    assert!(rt.state.features.opencode.compose.outgoing.is_empty());
    assert!(rt.state.composer_attachments().is_empty());
}

#[test]
fn a_phones_parent_fallback_is_a_touch_target_and_opens_it() {
    let (replica, mut rt) = phone_window(true);
    assert!(open_from_sessions(&mut rt), "the OpenCode row is listed");
    let (_writes, said) = plug(&mut rt);
    session_info(&mut rt, &said);
    transcript(&mut rt, &said);

    let (rect, _) = rt
        .presented("opencode-open-terminal")
        .expect("the fallback is drawn while live");
    assert!(rect[3] >= 44.0, "a whole touch target, got {}", rect[3]);

    let at = rt.find("opencode-open-terminal").expect("the fallback");
    tap(&mut rt, at);
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
    assert!(
        rt.find("phone-back").is_some(),
        "Sessions stays one tap away"
    );
}

#[test]
fn a_phone_hides_the_terminal_keyboard_on_the_timeline_and_restores_it_on_return() {
    let (replica, mut rt) = phone_window(true);
    rt.update(|d, _| d.phone.as_mut().expect("a phone").keyboard = true);
    settle(&mut rt);
    assert!(rt.state.phone_keyboard_visible());
    assert!(rt.find("phone-keyboard").is_some());

    assert!(open_from_sessions(&mut rt), "the OpenCode row is listed");
    assert_eq!(rt.state.shown_resource(), Some(&agent()));
    assert!(
        !rt.state.phone_keyboard_visible(),
        "a timeline is not a terminal and takes no key bar"
    );
    assert!(rt.find("phone-keyboard").is_none());

    let (rect, _) = rt
        .presented("opencode-open-terminal")
        .expect("the parent terminal is reachable");
    assert!(rect[3] >= 44.0, "a whole touch target, got {}", rect[3]);
    let at = rt.find("opencode-open-terminal").expect("the fallback");
    tap(&mut rt, at);

    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
    assert!(
        rt.state.phone_keyboard_visible(),
        "the terminal's keyboard comes back with it"
    );
    assert!(rt.find("phone-keyboard").is_some());
    assert!(rt.find("phone-back").is_some());
}

#[test]
fn a_phone_never_asks_a_hidden_layout_sibling() {
    let hidden = ResourceId::local(41);
    let (replica, mut rt) = phone_window_on(
        endpoint_server(),
        true,
        false,
        &[(hidden.clone(), "opencode", "ses_hidden")],
    );
    rt.update(|d, _| d.show(&agent(), "work"));
    settle(&mut rt);
    assert_eq!(asked(&replica).len(), 1, "the shown session is asked once");
    let _ = replica.client.take_outbound();

    // A stale split (before the phone's next refresh) still must not make
    // the hidden agent session a pane the window follows.
    let tree = LayoutNode::Split {
        dir: SplitDir::Horizontal,
        ratio: 0.5,
        left: Box::new(LayoutNode::Leaf(agent())),
        right: Box::new(LayoutNode::Leaf(hidden.clone())),
    };
    let clock = rt.clock;
    rt.update(|d, tx| {
        d.phone.as_mut().expect("a phone").tree = Some(tree.clone());
        d.connection.layout = Some(tree);
        d.connection.others.insert(hidden.clone(), None);
        crate::features::poll(d, clock, tx);
    });
    assert!(
        asked(&replica).is_empty(),
        "a hidden layout sibling is never asked"
    );
    assert!(rt.state.features.opencode.live.seen(&hidden).is_none());
}

#[test]
fn lab_off_and_native_ios_keep_the_phone_list_empty() {
    for (lab, native) in [(false, false), (true, true)] {
        let (_replica, rt) = phone_window_on(endpoint_server(), lab, native, &[]);
        let desk = &rt.state;
        assert!(
            !desk.addressable().iter().any(|r| r.id == agent()),
            "lab {lab}, native {native}: not a place to go"
        );
        assert!(!crate::features::opencode::shows(desk, &agent()));
        assert!(!desk.is_document(&agent()));
    }
}
