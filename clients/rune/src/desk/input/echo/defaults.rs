//! Fresh views for every explicit/default choice, including real native
//! target-bound dispatch. No earlier prediction can mask a dropped input.
use crate::desk::Desk;
use crate::desk::native_input::{Action, Bridge, Operation};
use crate::test_support::{self, terminal::Replica};
use rune::Runtime;

#[test]
fn predictive_echo_defaults_and_explicit_choices_preserve_delivery() {
    for (phone, native, remote, default) in [
        (false, false, false, false),
        (false, false, true, true),
        (true, false, false, false),
        (true, false, true, true),
        (true, true, false, false),
        (true, true, true, false),
    ] {
        for value in [None, Some(true), Some(false)] {
            let (mut replica, mut rt) = fixture(phone, native, remote, value);
            let view = replica.views[0];
            let before = replica.client.acquire_view(view).unwrap();
            let _ = replica.client.take_outbound();
            type_text(&mut rt, native, "é");
            let predicts = value.unwrap_or(default);
            let pending = replica.client.acquire_view(view).unwrap();
            assert_eq!(
                pending.row_text(pending.cursor.row),
                if predicts { "$ xé" } else { "$ x" }
            );
            assert_eq!(pending.cursor.col, before.cursor.col + u16::from(predicts));
            let sent = test_support::sent(&replica.client);
            assert_eq!(
                sent.iter()
                    .filter(|f| matches!(f,
                        phux_protocol::wire::frame::FrameKind::InputKey { event, .. }
                        if event.text.as_deref() == Some("é")
                    ))
                    .count(),
                1,
                "waiting for output must still send each input exactly once"
            );
            replica.feed("é");
            let echoed = replica.client.acquire_view(view).unwrap();
            assert_eq!(echoed.row_text(echoed.cursor.row), "$ xé");
            assert_eq!(echoed.cursor.col, before.cursor.col + 1);
        }
    }
}

#[test]
fn native_backspace_does_not_erase_before_the_server_unless_opted_in() {
    for value in [None, Some(true), Some(false)] {
        let (mut replica, mut rt) = fixture(true, true, true, value);
        replica.feed("abc");
        let mut bridge = Bridge::default();
        native_action(
            &mut bridge,
            &mut rt,
            Action::Key {
                name: "Backspace".to_owned(),
                ctrl: false,
                alt: false,
                shift: false,
                command: false,
            },
        );
        let pending = replica.client.acquire_view(replica.views[0]).unwrap();
        let predicts = value.unwrap_or(false);
        assert_eq!(
            pending.row_text(pending.cursor.row),
            if predicts { "$ xab" } else { "$ xabc" }
        );
        assert_eq!(pending.cursor.col, if predicts { 5 } else { 6 });
        replica.feed("\u{8} \u{8}");
        let echoed = replica.client.acquire_view(replica.views[0]).unwrap();
        assert_eq!(echoed.row_text(echoed.cursor.row), "$ xab");
        assert_eq!(echoed.cursor.col, 5);
    }
}

fn fixture(
    phone: bool,
    native: bool,
    remote: bool,
    value: Option<bool>,
) -> (Replica, Runtime<Desk>) {
    let mut replica = Replica::new(80, 24, 1);
    replica.feed("\r\n$ ");
    let mut desk = test_support::window().with_phone(phone);
    replica.show(&mut desk);
    desk.native = native.then(crate::mobile::Platform::test);
    desk.machines.current = remote.then(|| "test computer".to_owned());
    desk.predictive_echo = value;
    let mut rt = test_support::app(
        desk,
        if phone {
            test_support::PHONE
        } else {
            test_support::SIZE
        },
        2.0,
    );
    rt.on_key = Some(Desk::key);
    rt.frame(0.0);
    // A guess draws only once the program has echoed one.
    type_text(&mut rt, native, "x");
    let _ = replica.client.acquire_view(replica.views[0]);
    replica.feed("x");
    let _ = replica.client.acquire_view(replica.views[0]);
    (replica, rt)
}

fn type_text(rt: &mut Runtime<Desk>, native: bool, text: &str) {
    if native {
        native_action(
            &mut Bridge::default(),
            rt,
            Action::Text {
                text: text.to_owned(),
            },
        );
    } else {
        rt.key(crate::keys::plain(rune::Key::Text(text.to_owned())));
    }
    rt.frame(1.0 / 60.0);
}

fn native_action(bridge: &mut Bridge, rt: &mut Runtime<Desk>, action: Action) {
    let snapshot = bridge.snapshot(rt);
    assert_eq!(snapshot.kind, "terminal");
    assert!(
        bridge
            .apply(
                rt,
                Operation {
                    token: snapshot.token,
                    revision: snapshot.revision,
                    action,
                }
            )
            .unwrap()
    );
}
