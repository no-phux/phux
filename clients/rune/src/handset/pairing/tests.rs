use super::*;
use crate::handset::store::tests::issued;

fn link(name: &str) -> String {
    format!(
        "https://phux.sh/connect?quic=quic://mini.tailnet.ts.net:8788&name={name}&fp={}&ca=sha256:{}&token={}&enroll={}",
        "ab".repeat(32),
        "cd".repeat(32),
        "ef".repeat(32),
        "12".repeat(32)
    )
}

fn computer() -> Computer {
    serde_json::from_value(serde_json::json!({
        "endpoint": "quic://mini.tailnet.ts.net:8788", "key_id": "00"
    }))
    .unwrap()
}

fn enroll(flow: &mut Flow) -> u64 {
    assert!(flow.receive(&link("Studio%20mini")).0);
    match flow.confirm() {
        Some(Job::Enroll {
            generation, invite, ..
        }) => {
            assert_eq!(invite.ticket, "12".repeat(32));
            generation
        }
        other => panic!("expected an enrollment, got {other:?}"),
    }
}

#[test]
fn handset_reviews_enrolls_and_retries_the_same_identity_after_save_failure() {
    use crate::test_support::{drive, play};

    fn flow(desk: &mut crate::Desk) -> &mut Flow {
        let native = desk.native.as_mut().unwrap();
        &mut native.handset.as_mut().unwrap().flow
    }

    let mut rt = crate::handset::tests::welcome();
    let board = rune::clipboard::memory();
    board.set_text(&link("Studio%20mini"));
    rt.use_clipboard(&board);
    play(&mut rt, 0.2);
    drive::reveal(&mut rt, "handset-paste");
    drive::tap(&mut rt, "handset-paste", 0.3);
    play(&mut rt, 0.2);
    assert!(rt.find("handset-review").is_some());
    assert!(rt.find("handset-confirm").is_some());
    assert!(rt.find("handset-paste").is_none());

    // Intercept jobs before Shell starts a network or storage worker.
    let mut job = None;
    rt.update(|desk, _| job = flow(desk).confirm());
    let Some(Job::Enroll { generation, .. }) = job else {
        panic!("expected enrollment");
    };
    play(&mut rt, 0.2);
    assert!(rt.find("handset-enrolling").is_some());
    assert!(rt.find("handset-confirm").is_none());
    assert!(rt.find("handset-cancel").is_some());

    let staged = Arc::new(issued("mini.tailnet.ts.net"));
    rt.update(|desk, _| {
        let effect = flow(desk).finished(generation, Outcome::Unsaved(Arc::clone(&staged)));
        assert!(matches!(effect, Effect::Nothing));
    });
    play(&mut rt, 0.2);
    assert!(rt.find("handset-finish").is_some());
    drive::tap(&mut rt, "handset-problem-ok", 1.2);
    play(&mut rt, 0.2);
    assert!(rt.find("handset-problem").is_none());
    assert!(rt.find("handset-retry").is_some());
    rt.update(|desk, _| {
        let Some(Job::Save { issued, name, .. }) = flow(desk).confirm() else {
            panic!("retry must save without enrolling again");
        };
        assert!(Arc::ptr_eq(&issued, &staged));
        assert_eq!(name, "Studio mini");
    });
}

#[test]
fn a_link_is_reviewed_then_enrolled_then_saved_and_opened() {
    let mut flow = Flow::default();
    assert!(matches!(flow.stage, Stage::Welcome));
    assert!(flow.confirm().is_none(), "nothing to confirm on welcome");
    assert!(flow.receive(&link("Studio%20mini")).0);
    let Stage::Review(invite) = &flow.stage else {
        panic!("review")
    };
    assert_eq!(invite.name, "Studio mini");
    assert_eq!(invite.host, "mini.tailnet.ts.net");
    let generation = match flow.confirm() {
        Some(Job::Enroll { generation, .. }) => generation,
        other => panic!("{other:?}"),
    };
    assert!(matches!(flow.stage, Stage::Enrolling(..)));
    assert!(flow.is_busy());
    assert!(flow.confirm().is_none(), "one enrollment at a time");
    let effect = flow.finished(generation, Outcome::Saved(computer()));
    assert!(matches!(effect, Effect::Connect(c) if c == computer()));
    assert!(matches!(flow.stage, Stage::Welcome));
    assert!(!flow.is_busy());
}

#[test]
fn a_link_without_a_name_is_called_by_its_host() {
    let mut flow = Flow::default();
    assert!(flow.receive(&link("").replace("&name=", "&x=")).0);
    let Stage::Review(invite) = &flow.stage else {
        panic!("review")
    };
    assert_eq!(invite.name, "mini.tailnet.ts.net");
}

#[test]
fn a_bad_link_or_one_during_enrollment_is_a_problem_not_a_stage() {
    let mut flow = Flow::default();
    assert!(!flow.receive("https://example.com").0);
    assert_eq!(
        flow.problem.as_ref().unwrap().title,
        "That isn't a pairing link"
    );
    assert!(
        !flow.problem.as_ref().unwrap().message.contains("enroll="),
        "the parser's reason is not shown"
    );
    assert!(matches!(flow.stage, Stage::Welcome));
    enroll(&mut flow);
    assert!(!flow.receive(&link("other")).0);
    assert_eq!(
        flow.problem.as_ref().unwrap().title,
        "Pairing is already under way"
    );
    assert!(matches!(flow.stage, Stage::Enrolling(..)));
}

#[test]
fn failures_that_spent_nothing_keep_the_code_and_others_return_to_welcome() {
    for (error, failure, keeps) in [
        ("the server did not answer", Failure::Unreachable, true),
        (
            "the server did not answer; the pairing code may already be used",
            Failure::Unanswered,
            false,
        ),
        (
            "Could not save the device key: the phone's key store is locked.",
            Failure::DeviceKey,
            true,
        ),
        (
            "the server refused this device's credential",
            Failure::CodeRejected,
            false,
        ),
        (
            "enrollment refused: ticket spent",
            Failure::CodeRejected,
            false,
        ),
        ("tls handshake failed", Failure::Other, false),
    ] {
        assert_eq!(Failure::classify(error), failure, "{error}");
        let mut flow = Flow::default();
        let generation = enroll(&mut flow);
        let _ = flow.finished(generation, Outcome::Failed(error.to_owned()));
        assert_eq!(flow.problem, Some(failure.problem("Studio mini")));
        assert_eq!(matches!(flow.stage, Stage::Review(_)), keeps, "{error}");
        assert_eq!(matches!(flow.stage, Stage::Welcome), !keeps, "{error}");
        assert!(!flow.is_busy());
        if keeps {
            assert!(matches!(flow.confirm(), Some(Job::Enroll { .. })), "retry");
        }
    }
}

#[test]
fn a_failed_save_retries_the_issued_identity_and_cancel_discards_it() {
    let mut flow = Flow::default();
    let generation = enroll(&mut flow);
    let staged = Arc::new(issued("mini.tailnet.ts.net"));
    let _ = flow.finished(generation, Outcome::Unsaved(Arc::clone(&staged)));
    let Stage::Finish { name, .. } = &flow.stage else {
        panic!("finish")
    };
    assert_eq!(name, "Studio mini");
    assert_eq!(
        flow.problem.as_ref().unwrap().title,
        "Couldn't save this pairing"
    );
    let Some(Job::Save {
        generation, issued, ..
    }) = flow.confirm()
    else {
        panic!("a save retry")
    };
    assert!(
        Arc::ptr_eq(&issued, &staged),
        "the same identity, no new ticket"
    );
    let _ = flow.finished(generation, Outcome::Unsaved(issued));
    let discarded = flow.cancel().expect("the unsaved identity to discard");
    assert!(Arc::ptr_eq(&discarded, &staged));
    assert!(matches!(flow.stage, Stage::Welcome));
    assert!(flow.problem.is_none());
}

#[test]
fn cancelling_while_a_save_is_in_flight_keeps_its_key() {
    let mut flow = Flow::default();
    let generation = enroll(&mut flow);
    let staged = Arc::new(issued("mini.tailnet.ts.net"));
    let _ = flow.finished(generation, Outcome::Unsaved(Arc::clone(&staged)));
    assert!(matches!(flow.confirm(), Some(Job::Save { .. })));
    assert!(
        flow.cancel().is_none(),
        "the save may still land; its computer needs the key"
    );
    assert!(matches!(flow.stage, Stage::Welcome));
}

#[test]
fn an_outcome_from_a_cancelled_or_superseded_pairing_lands_nowhere() {
    let mut flow = Flow::default();
    let stale = enroll(&mut flow);
    assert!(flow.cancel().is_none());
    assert!(matches!(
        flow.finished(stale, Outcome::Saved(computer())),
        Effect::Nothing
    ));
    assert!(matches!(flow.stage, Stage::Welcome));
    let _ = flow.finished(stale, Outcome::Failed("did not answer".into()));
    assert!(flow.problem.is_none(), "a stale failure says nothing");

    // A newer pairing started; the older answer still lands nowhere.
    let current = enroll(&mut flow);
    assert_ne!(stale, current);
    assert_eq!(flow.generation().load(Ordering::SeqCst), current);
    let _ = flow.finished(stale, Outcome::Failed("did not answer".into()));
    assert!(matches!(flow.stage, Stage::Enrolling(..)));
    assert!(flow.is_busy());
    assert!(matches!(
        flow.finished(current, Outcome::Saved(computer())),
        Effect::Connect(_)
    ));
}

#[test]
fn redaction_removes_the_ticket_and_token() {
    let ticket = "12".repeat(32);
    let token = "ef".repeat(32);
    let error = format!("enrollment refused ticket {ticket} with token {token}");
    let redacted = redact(error, &[&ticket, &token, ""]);
    assert!(!redacted.contains(&ticket) && !redacted.contains(&token));
    assert_eq!(redacted.matches("[redacted]").count(), 2);
    assert_eq!(Failure::classify(&redacted), Failure::CodeRejected);
}

#[test]
fn only_pairing_links_are_taken_from_the_system() {
    assert!(is_pairing_link(&link("x")));
    assert!(is_pairing_link("phux://connect?quic=x"));
    assert!(is_pairing_link("phux://connect#token=x"));
    assert!(!is_pairing_link("phux://inbox/1"));
    assert!(!is_pairing_link("phux://pane?id=1"));
    assert!(!is_pairing_link("https://phux.sh/connections"));
}

#[test]
fn enrolling_shows_the_code_of_the_key_it_enrolls() {
    let mut flow = Flow::default();
    assert!(flow.receive(&link("Studio%20mini")).0);
    let Some(Job::Enroll { invite, key, .. }) = flow.confirm() else {
        panic!("expected an enrollment");
    };
    let code = pairing_code(&invite.ticket, key.as_ref()).unwrap();
    let Stage::Enrolling(_, Some(shown)) = &flow.stage else {
        panic!("enrolling shows a code");
    };
    assert_eq!(shown.replace(' ', ""), code);
    assert_eq!(shown.len(), 7, "{shown} is grouped 3 + 3");
    assert_eq!(spaced("123456"), "123 456");
}
