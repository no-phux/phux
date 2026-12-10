//! The OpenCode timeline on the desktop-hosted phone (`--phone`): listed on
//! Sessions, opened read-only, following its real connection, and never
//! given a writer.
//!
//! The peer is a desktop window, not the native iOS host: `native` stays
//! `None` here and the phone form is Rune's. That distinction is what the
//! feature gate reads (`view::drawn`).

use std::sync::mpsc::{Receiver, Sender};

use opencode_kit::client::{Incoming, Write};
use opencode_kit::model::{Attachment, Pending};
use phux_client_core::layout::{LayoutNode, SplitDir};
use rune::{Key, KeyEvent, Mods, TextEdit};
use session_view::composer::ComposerHost as _;
use session_view::dock::DockHost as _;

use super::*;
use crate::features::opencode::compose;
use crate::test_support::PHONE;

/// A phone window on `replica` with the lab as `lab` says, its first
/// terminal on screen, and every agent in `more` listed beside the fixture
/// session. `native` puts the native iOS host on it instead of Rune's.
fn phone_window_on(
    replica: Replica,
    lab: bool,
    native: bool,
    more: &[(ResourceId, &str, &str)],
) -> (Replica, Runtime<Desk>) {
    let mut agents = vec![(agent(), "opencode", NATIVE)];
    agents.extend_from_slice(more);
    list_agents_on(&replica.client, &replica.terminal, &agents);
    let mut desk = replica.window().with_phone(true);
    desk.settings_open = false;
    replica.show(&mut desk);
    if native {
        desk.native = Some(crate::mobile::Platform::test());
    }
    if lab {
        desk.labs.flags.insert(OPENCODE_TIMELINE.to_owned(), true);
    }
    let mut rt =
        crate::test_support::runtime(desk, crate::ui::view, PHONE, rune::Env::new(true, SCALE));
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

/// Open the phone's Sessions page and press the row for the fixture agent.
fn open_from_sessions(rt: &mut Runtime<Desk>) {
    rt.update(|d, _| d.open_phone_sessions());
    settle(rt);
    let (x, y) = rt
        .find(&format!("phone-session-pane-{}", agent()))
        .expect("the OpenCode row is listed");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
}

fn snap_phone(rt: &mut Runtime<Desk>, name: &str, what: &str) {
    let gpu = crate::test_support::gpu();
    rt.set_srgb_blend(true);
    let size = (
        crate::num::sat_u32(PHONE.0 * SCALE),
        crate::num::sat_u32(PHONE.1 * SCALE),
    );
    let pixels = crate::ui::offscreen_as_app(gpu, rt, size);
    assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[0] != p[1]));
    crate::test_support::snap::frame("opencode-phone", name, rt, size, &pixels, what);
}

#[test]
fn a_phone_opens_the_timeline_from_its_sessions_row() {
    let (_replica, mut rt) = phone_window(true);
    assert!(
        rt.state.addressable().iter().any(|r| r.id == agent()),
        "the lab lets the phone list the OpenCode session"
    );

    open_from_sessions(&mut rt);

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
    let (replica, mut rt, writes, said) = phone_timeline();
    assert_eq!(rt.state.shown_resource(), Some(&agent()));

    let fixture = session_view::fixture::transcript(1_700_000_000_000, false);
    said.send(Incoming::Messages {
        session: NATIVE.to_owned(),
        messages: fixture.messages,
    })
    .expect("the fixture transcript");
    settle(&mut rt);
    assert!(
        texts(&rt).contains("Can another Rune app render an OpenCode session"),
        "the transcript came through the live connection: {}",
        texts(&rt)
    );
    assert!(
        texts(&rt).contains("read-only"),
        "the live pane says it is read-only: {}",
        texts(&rt)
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
    assert!(
        writes.try_iter().next().is_none(),
        "the timeline took no write"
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
    let (replica, mut rt, _writes, _said) = phone_timeline();
    let (rect, _) = rt
        .presented("opencode-open-terminal")
        .expect("the fallback is drawn while live");
    assert!(rect[3] >= 44.0, "a whole touch target, got {}", rect[3]);

    let (x, y) = rt.find("opencode-open-terminal").expect("the fallback");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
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

/// The after frame: Sessions with the OpenCode row, then its live timeline
/// with the parent fallback, on the phone.
#[test]
fn phone_opencode_visual_review_frames() {
    let (_replica, mut rt) = phone_window(true);
    rt.update(|d, _| d.open_phone_sessions());
    settle(&mut rt);
    assert!(
        rt.find(&format!("phone-session-pane-{}", agent()))
            .is_some()
    );
    snap_phone(
        &mut rt,
        "sessions",
        "the phone's Sessions page with the lab on: its parent terminal and the OpenCode agent session",
    );

    rt.update(|d, _| d.close_phone_navigation());
    rt.update(|d, _| d.show(&agent(), "work"));
    settle(&mut rt);
    let (_writes, said) = rt
        .state
        .features
        .opencode
        .live
        .plug(&agent(), "http://127.0.0.1:9");
    settle(&mut rt);
    let fixture = session_view::fixture::transcript(1_700_000_000_000, false);
    said.send(Incoming::Messages {
        session: NATIVE.to_owned(),
        messages: fixture.messages,
    })
    .expect("the fixture transcript");
    settle(&mut rt);
    snap_phone(
        &mut rt,
        "timeline-live",
        "the phone following an OpenCode agent session's timeline read-only, with the parent terminal fallback",
    );
}
