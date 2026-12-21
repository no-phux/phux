use super::*;
use opencode_kit::model::{Part, parse_messages};
use serde_json::json;

#[test]
fn direct_deltas_only_advance_a_followed_uninterrupted_reply() {
    let id = "ses_direct";
    let reply = "msg_direct";
    let on = HashSet::from([id.to_owned()]);
    let data = json!({"sessionID": id, "assistantMessageID": reply, "ordinal": 0});
    let mut oc = OpenCode::default();
    oc.merge(id.into(), Vec::new());
    assert!(oc.apply("session.step.started", &data, &on).0);
    assert!(oc.apply("session.text.started", &data, &on).0);
    let delta = StreamDelta {
        kind: opencode_kit::client::DeltaKind::Text,
        session_id: id.into(),
        assistant_message_id: reply.into(),
        ordinal: Some(0),
        part_id: None,
        delta: "hello".into(),
        location: None,
        hub_at_us: None,
    };
    let old = oc.sessions[id].version;
    assert!(!oc.apply_delta(&delta, &HashSet::new()));
    assert_eq!(oc.sessions[id].version, old);
    assert!(oc.apply_delta(&delta, &on));
    assert_eq!(oc.sessions[id].changed_from(old), Some(0));
    oc.mark_gapped(&on);
    let before = oc.sessions[id].version;
    assert!(!oc.apply_delta(&delta, &on));
    assert_eq!(oc.sessions[id].version, before);
    let body = &oc.sessions[id].transcript.open_reply().unwrap().parts[0];
    assert!(matches!(body, Part::Text { text } if text.as_cow() == "hello"));
}

#[test]
fn an_inbox_refresh_keeps_the_first_live_reply_delta() {
    let id = "ses_stream_after_inbox_refresh";
    let reply = "msg_stream_after_inbox_refresh";
    let on = HashSet::from([id.to_owned()]);
    let data = json!({"sessionID": id, "assistantMessageID": reply, "ordinal": 0});
    let mut oc = OpenCode::default();
    oc.merge(id.to_owned(), Vec::new());
    assert!(oc.apply("session.step.started", &data, &on).0);
    assert!(oc.apply("session.text.started", &data, &on).0);

    // The inbox-delivered page returns the empty persisted part before
    // the first SSE delta. It must not turn a followed step into a gap.
    oc.merge(
        id.to_owned(),
        parse_messages(&json!({"data": [{
            "id": reply, "type": "assistant", "time": {"created": 1},
            "content": [{"type": "text", "text": ""}],
        }]})),
    );
    let mut delta = data;
    delta["delta"] = json!("Still working; you can stop this turn.");
    assert!(oc.apply("session.text.delta", &delta, &on).0);
    let transcript = &oc.sessions[id].transcript;
    let body = transcript.open_reply().unwrap().parts.first().unwrap();
    assert!(matches!(body, Part::Text { text } if text == delta["delta"].as_str().unwrap()));
}

#[test]
fn stream_drop_gap_holds_back_mid_gap_deltas_and_requests_reread_on_step_end() {
    let id = "ses_gap_test";
    let reply = "msg_gap_test";
    let on = HashSet::from([id.to_owned()]);
    let data = json!({"sessionID": id, "assistantMessageID": reply, "ordinal": 0});
    let mut oc = OpenCode::default();
    assert!(oc.merge(id.to_owned(), Vec::new()));
    assert!(oc.apply("session.step.started", &data, &on).0);
    assert!(oc.apply("session.text.started", &data, &on).0);
    let mut d1 = data.clone();
    d1["delta"] = json!("Hello ");
    assert!(oc.apply("session.text.delta", &d1, &on).0);

    // Stream drops mid-reply: mark open steps gapped.
    oc.mark_gapped(&on);
    let mut d2 = data.clone();
    d2["delta"] = json!("missed-middle world");
    let (changed, reread) = oc.apply("session.text.delta", &d2, &on);
    assert!(!changed, "mid-gap delta must be held back");
    assert_eq!(reread, None);

    // Step ends without full text: requests a page reread.
    let (_, reread) = oc.apply("session.step.ended", &data, &on);
    assert_eq!(reread.as_deref(), Some(id));

    // Authoritative page reconciles through merge_caught.
    assert!(oc.merge(
        id.to_owned(),
        parse_messages(&json!({"data": [{
            "id": reply, "type": "assistant", "time": {"created": 1, "completed": 2},
            "content": [{"type": "text", "text": "Hello full world"}],
        }]})),
    ));
    let msg = &oc.sessions[id].transcript.messages[0];
    let text = match msg {
        Message::Assistant(a) => match a.parts.first() {
            Some(Part::Text { text }) => text.as_cow().into_owned(),
            _ => String::new(),
        },
        _ => String::new(),
    };
    assert_eq!(text, "Hello full world");
    assert!(oc.sessions[id].gapped.is_empty());
}

#[test]
fn changed_from_walks_newer_edits_and_bounds_the_retained_window() {
    let id = "ses_changed_from";
    let mut session = Session::new(Transcript::new(
        id.to_owned(),
        vec![
            Message::User {
                id: "u1".to_owned(),
                text: "one".to_owned().into(),
            },
            Message::User {
                id: "u2".to_owned(),
                text: "two".to_owned().into(),
            },
            Message::User {
                id: "u3".to_owned(),
                text: "three".to_owned().into(),
            },
        ],
    ));
    let v0 = session.version;
    session.record_edit(2);
    let v1 = session.version;
    session.record_edit(1);
    let v2 = session.version;
    session.record_edit(1);
    let v3 = session.version;
    assert_eq!(session.changed_from(v3), Some(3));
    assert_eq!(session.changed_from(v2), Some(1));
    assert_eq!(session.changed_from(v1), Some(1));
    assert_eq!(session.changed_from(v0), Some(1));

    for at in 0..EDIT_LOG_CAP {
        session.record_edit(at % 3);
    }
    let v = session.version;
    assert_eq!(session.changed_from(v), Some(3));
    assert_eq!(session.changed_from(v - 1), Some((EDIT_LOG_CAP - 1) % 3));
    assert_eq!(
        session.changed_from(v - (EDIT_LOG_CAP as u64 + 1)),
        None,
        "a version predating the retained edit window invalidates everything"
    );
}

#[test]
fn stream_drop_before_initial_hydration_arms_gap_barrier_for_first_page() {
    let id = "ses_pre_gap";
    let reply = "msg_pre_gap";
    let on = HashSet::from([id.to_owned()]);
    let mut oc = OpenCode::default();
    // Stream drops before any Messages page ever arrived.
    oc.mark_gapped(&on);
    assert!(oc.merge(
        id.to_owned(),
        parse_messages(&json!({"data": [{
            "id": reply, "type": "assistant", "time": {"created": 1},
            "content": [{"type": "text", "text": "partial"}],
        }]})),
    ));
    // An open step from that first post-drop page must join the gap barrier.
    let delta = json!({
        "sessionID": id,
        "assistantMessageID": reply,
        "ordinal": 0,
        "delta": " stray-middle",
    });
    assert!(
        !oc.apply("session.text.delta", &delta, &on).0,
        "delta for an open step discovered after a pre-hydration drop must be held back"
    );
}
