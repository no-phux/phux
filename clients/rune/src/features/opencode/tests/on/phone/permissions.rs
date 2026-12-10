//! Permission decisions stay deliberate, and their scope stays readable.

use super::*;

pub(super) fn read_request(rt: &mut Runtime<Desk>, said: &Sender<Incoming>) {
    read_request_for(rt, said, &["notes.txt".to_owned()]);
}

fn read_request_for(rt: &mut Runtime<Desk>, said: &Sender<Incoming>, resources: &[String]) {
    said.send(Incoming::Event {
        ty: "permission.asked".to_owned(),
        data: serde_json::json!({
            "id": "per_phone_read",
            "sessionID": NATIVE,
            "action": "read",
            "resources": resources,
            "message": "Read notes.txt",
            "save": ["notes.txt"]
        }),
    })
    .unwrap();
    settle(rt);
}

#[test]
fn phone_permission_requires_a_deliberate_press_without_terminal_input() {
    let (replica, mut rt, writes, said) = phone_timeline();
    read_request(&mut rt, &said);
    assert!(
        rt.find("prompt").is_none(),
        "the request takes the composer’s place"
    );
    assert!(
        rt.find("opencode-phone-send").is_none(),
        "the request owns the dock"
    );
    rt.update(|_, tx| tx.focus("perm-once", true));
    settle(&mut rt);
    for key in [Key::Enter, Key::Text(" ".into())] {
        rt.key(KeyEvent {
            key,
            mods: Mods::default(),
        });
    }
    settle(&mut rt);
    assert!(writes.try_recv().is_err(), "ordinary keys did not approve");
    let approve = rt.find("perm-once").expect("OpenCode's Allow once control");
    tap(&mut rt, approve);
    assert!(matches!(
        writes.try_recv(),
        Ok(Write::Permission { session, request, decision })
            if session == NATIVE && request == "per_phone_read" && decision == "once"
    ));
    assert!(writes.try_recv().is_err());
    crate::test_support::no_terminal_input(&rt.state);
    assert!(replica.client.take_outbound().is_empty());
}

#[test]
fn a_long_permission_keeps_the_last_resource_and_decisions_reachable() {
    let (_replica, mut rt, writes, said) = phone_timeline();
    rt.set_viewport((320.0, 568.0), crate::test_support::SCALE);
    let resources: Vec<_> = (0..24)
        .map(|i| format!("review/notes-{i:02}.txt"))
        .collect();
    read_request_for(&mut rt, &said, &resources);
    let last = resources.last().expect("the last requested resource");
    let last_visible = |rt: &Runtime<Desk>| {
        rt.elements()
            .into_iter()
            .any(|e| e.text.as_ref() == Some(last) && e.visible[2] > 0.0 && e.visible[3] > 0.0)
    };
    assert!(!last_visible(&rt));
    rt.update(|_, tx| tx.scroll_to_instant("permission-details-per_phone_read", 0.0, 10_000.0));
    settle(&mut rt);
    assert!(
        last_visible(&rt),
        "the user can inspect all requested resources"
    );
    for key in ["perm-deny", "perm-once", "perm-always"] {
        let target = crate::ui::element(&rt, key);
        assert!(
            target.visible[2] >= 44.0 && target.visible[3] >= 44.0,
            "{key}"
        );
    }
    assert!(
        writes.try_recv().is_err(),
        "scrolling does not decide a request"
    );
}
