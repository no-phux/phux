//! Session ids and versions can repeat after a connection or window changes.
use super::*;
use opencode_kit::model::Message;
use session_view::TimelineHost as _;
use session_view::composer::ComposerHost as _;

fn replace(rt: &mut Runtime<Desk>, words: &str) {
    rt.update(|d, _| {
        let oc = &mut d.features.opencode;
        oc.forget();
        oc.merge(
            NATIVE.to_owned(),
            vec![Message::User {
                id: "same-message".to_owned(),
                text: words.to_owned(),
            }],
        );
        d.show(&agent(), "work");
    });
    settle(rt);
    assert_eq!(rt.state.transcript_version(NATIVE), Some(1));
    assert!(
        texts(rt).contains(words),
        "the current store's prompt is drawn"
    );
}

#[test]
fn replacing_a_transcript_store_retires_same_session_version_caches() {
    let (_replica, mut rt) = timeline(true);
    replace(&mut rt, "First connection prompt");
    let old = rt.state.transcript_source_id();
    let projection = |d: &Desk| session_view::timeline::rows(d, d.transcript(NATIVE).unwrap());
    let old_rows = projection(&rt.state);
    assert!(std::rc::Rc::ptr_eq(&old_rows, &projection(&rt.state)));
    settle(&mut rt);
    assert_eq!(
        rt.state.transcript_source_id(),
        old,
        "ordinary polls keep identity"
    );
    replace(&mut rt, "Other connection prompt");
    assert_ne!(rt.state.transcript_source_id(), old);
    assert!(!std::rc::Rc::ptr_eq(&old_rows, &projection(&rt.state)));
    let words = texts(&rt);
    assert!(!words.contains("First connection prompt"), "{words}");
}

#[test]
fn windows_with_equal_session_versions_have_distinct_transcript_sources() {
    let (_first, mut first) = timeline(true);
    replace(&mut first, "First window prompt");
    let (_second, mut second) = timeline(true);
    replace(&mut second, "Other window prompt");
    assert_ne!(
        first.state.transcript_source_id(),
        second.state.transcript_source_id()
    );
    settle(&mut first);
    assert!(texts(&first).contains("First window prompt"));
    assert!(!texts(&first).contains("Other window prompt"));
    assert!(!texts(&second).contains("First window prompt"));
}

#[test]
fn replacing_a_connection_retires_hidden_transcripts_before_reopening() {
    let (replica, mut rt) = timeline(true);
    replace(&mut rt, "Hidden connection prompt");
    let old = rt.state.transcript_source_id();
    rt.update(|d, _| {
        *d.composer_edit_mut() = rune::TextEdit::new("Private connection draft");
    });
    assert_eq!(rt.state.composer_edit().text, "Private connection draft");
    rt.update(|d, _| d.show(&replica.terminal, "work"));
    settle(&mut rt);
    assert!(
        rt.state.transcript(NATIVE).is_some(),
        "hiding keeps the current store"
    );
    assert!(!rt.state.features.opencode.live.holds_credential());

    let other = endpoint_server();
    list_agent(&other.client, &other.terminal, "opencode");
    rt.update(|d, _| other.attach(d));
    settle(&mut rt);
    assert!(
        rt.state.transcript(NATIVE).is_none(),
        "the hidden old store is retired"
    );
    assert_ne!(rt.state.transcript_source_id(), old);
    rt.update(|d, _| d.show(&agent(), "work"));
    settle(&mut rt);
    assert!(!texts(&rt).contains("Hidden connection prompt"));
    assert_eq!(
        rt.state.composer_edit().text,
        "Private connection draft",
        "connection retirement preserves the person's unsent work"
    );
}
