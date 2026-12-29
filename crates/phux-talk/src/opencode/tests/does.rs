//! What is done in `OpenCode` for a talk.

use std::collections::BTreeSet;

use phux_core::OperationId;
use phux_protocol::v2::talk::{MAX_TELL_BYTES, Phase};
use phux_resource::creator::{AnswerVerdict, AskId, CallFailed, Reply};
use serde_json::{Value, json};
use tokio::join;

use crate::Tested;

use super::fake::{Fake, ROOT, run};

pub(super) const FIRST: OperationId = OperationId::from_bytes([1; 16]);
const SECOND: OperationId = OperationId::from_bytes([2; 16]);
pub(super) const FIRST_ID: &str = "msg_01010101010101010101010101010101";

fn choice(id: &str) -> Reply {
    Reply::Choice {
        chosen: BTreeSet::from([id.to_owned()]),
        custom: None,
    }
}

fn ask(id: &str) -> Tested<AskId> {
    Ok(AskId::new(id)?)
}

pub(super) fn paths(fake: &Fake) -> Vec<String> {
    fake.posts().into_iter().map(|(path, _)| path).collect()
}

pub(super) fn refused<T: std::fmt::Debug>(result: Result<T, CallFailed>) -> String {
    match result {
        Err(CallFailed::Refused { why }) => why,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_message_is_said_once() -> Tested {
    run(async |fake| {
        let sees = fake.talk();
        fake.world.borrow_mut().cuts = 2;
        let first = sees.talk.tell(FIRST, "one".to_owned());
        let second = sees.talk.tell(SECOND, "two".to_owned());
        // The first gets no answer twice, and the second does not overtake it.
        let (first, second) = join!(first, second);
        assert_eq!(first?, FIRST_ID);
        assert!(second.is_ok());
        let texts: Vec<_> = fake
            .posts()
            .into_iter()
            .map(|(_, body)| body["text"].clone())
            .collect();
        assert_eq!(texts, ["one", "one", "one", "two"]);
        assert_eq!(fake.posts()[0].1, json!({ "id": FIRST_ID, "text": "one" }));

        let again = sees.talk.tell(FIRST, "one".to_owned()).await;
        assert_eq!(again?, FIRST_ID);
        let other = sees.talk.tell(FIRST, "other".to_owned()).await;
        assert_eq!(refused(other), "OpenCode has another message of this name");
        Ok(())
    })
}

#[test]
fn a_message_that_is_refused_is_not_said_again() -> Tested {
    run(async |fake| {
        let sees = fake.talk();
        for text in ["", " \n", &"x".repeat(MAX_TELL_BYTES + 1)] {
            refused(sees.talk.tell(FIRST, text.to_owned()).await);
        }
        assert!(fake.posts().is_empty());
        for status in [400, 404, 409] {
            let no = json!({ "_tag": "Error", "message": "no\u{1b}[1m!" });
            fake.answers("POST /session/ses_1/prompt", status, no);
            let told = sees.talk.tell(FIRST, "a".to_owned()).await;
            assert_eq!(refused(told), "no!");
        }
        assert_eq!(fake.posts().len(), 3);
        Ok(())
    })
}

/// Whether it may have arrived is said as it is.
#[test]
fn a_message_that_gets_no_answer() -> Tested {
    run(async |mut fake| {
        let sees = fake.talk();
        // Nobody has to wait for that.
        tokio::time::pause();
        fake.world.borrow_mut().cuts = usize::MAX;
        let unknown = sees.talk.tell(FIRST, "a".to_owned()).await;
        assert!(
            matches!(unknown, Err(CallFailed::Unknown { .. })),
            "{unknown:?}"
        );
        assert!(fake.posts().len() > 5);
        fake.stop()?;
        let why = refused(sees.talk.tell(FIRST, "a".to_owned()).await);
        assert_eq!(why, "OpenCode's background service is not running");
        refused(sees.talk.stop().await);
        Ok(())
    })
}

#[test]
fn nothing_is_done_in_a_session_that_is_gone() -> Tested {
    run(async |fake| {
        fake.answers("GET /session/ses_1", 404, json!({}));
        let mut sees = fake.talk();
        sees.until(|sees| sees.phase() == Phase::Refused).await;
        let gone = "this session is not there any more";
        assert_eq!(refused(sees.talk.tell(FIRST, "a".to_owned()).await), gone);
        assert_eq!(refused(sees.talk.stop().await), gone);
        assert!(fake.posts().is_empty());
        // It ends when nobody asks any more.
        drop(sees.talk);
        assert!(sees.heard.next().await.is_none());
        Ok(())
    })
}

/// The agent started another one, which started one more. All are its own, and
/// a stranger is not.
#[test]
fn those_that_the_agent_started_belong_to_it() -> Tested {
    run(async |fake| {
        let session = |id: &str, parent: Value| {
            let location = json!({ "directory": "/a" });
            let data = json!({ "data": { "id": id, "parentID": parent, "location": location } });
            fake.has(&format!("/session/{id}"), data);
        };
        session("ses_2", json!(ROOT));
        session("ses_3", json!("ses_2"));
        session("ses_other", Value::Null);
        let active = json!({ "ses_3": {}, "ses_other": {} });
        fake.has("/session/active", json!({ "data": active }));
        let asked = json!([fake.asks("ses_3", "per_3")]);
        fake.has("/session/ses_3/permission", json!({ "data": asked }));
        fake.has("/session/ses_3/form", json!({ "data": [] }));
        let mut sees = fake.talk();
        sees.is_live().await;
        assert!(sees.cut.state.busy);
        assert_eq!(sees.asked[0].id, ask("per_3")?);
        let body = "Asked by an agent that this one started\nDirectory: /tmp\n\nls";
        assert_eq!(sees.asked[0].body.as_deref(), Some(body));

        // Another begins, and one that was there works again.
        fake.event("session.created", "ses_4", json!({ "parentID": "ses_3" }));
        fake.event("permission.asked", "ses_4", fake.asks("ses_4", "per_4"));
        fake.event("permission.asked", "ses_2", fake.asks("ses_2", "per_2"));
        fake.event(
            "session.created",
            "ses_5",
            json!({ "parentID": "ses_other" }),
        );
        fake.event("permission.asked", "ses_5", fake.asks("ses_5", "per_5"));
        fake.event(
            "permission.asked",
            "ses_other",
            fake.asks("ses_other", "per_6"),
        );
        sees.until(|sees| sees.asked.len() == 3).await;

        let yes = "POST /session/ses_4/permission/per_4/reply";
        fake.answers(yes, 204, Value::Null);
        assert_eq!(
            sees.talk.answer(ask("per_4")?, choice("once")).await,
            AnswerVerdict::Taken
        );
        assert_eq!(
            fake.posts(),
            [(yes.to_owned(), json!({ "decision": "once" }))]
        );
        sees.until(|sees| sees.asked.len() == 2).await;
        assert_eq!(
            sees.talk.answer(ask("per_6")?, choice("once")).await,
            AnswerVerdict::TooLate
        );

        fake.world.borrow_mut().posts.clear();
        fake.has(
            "/session/active",
            json!({ "data": { "ses_1": {}, "ses_3": {}, "ses_other": {} } }),
        );
        for id in ["ses_1", "ses_3"] {
            let path = format!("POST /session/{id}/interrupt?resume=true");
            fake.answers(&path, 200, json!({ "interrupted": id == "ses_3" }));
        }
        assert_eq!(sees.talk.stop().await, Ok(true));
        let stopped = ["ses_3", ROOT].map(|id| format!("POST /session/{id}/interrupt?resume=true"));
        // A permission that is left open stays on the screen of its terminal.
        let rejected = [("ses_3", "per_3"), ("ses_2", "per_2")];
        let rejected =
            rejected.map(|(id, ask)| format!("POST /session/{id}/permission/{ask}/reply"));
        assert_eq!(paths(&fake), [rejected, stopped].concat());

        // Nobody says that its question went with it.
        fake.has("/session/ses_3/permission", json!({ "data": [] }));
        fake.event("session.execution.interrupted", "ses_3", json!({}));
        sees.until(|sees| !sees.cut.state.busy && sees.asked.len() == 1)
            .await;
        fake.has("/session/active", json!({ "data": {} }));
        assert_eq!(sees.talk.stop().await, Ok(false));
        Ok(())
    })
}

/// The one that started it was there before the talk, and nothing was heard of
/// it since.
#[test]
fn one_that_a_silent_one_starts_belongs_to_it_too() -> Tested {
    run(async |fake| {
        for (id, parent) in [("ses_2", ROOT), ("ses_3", "ses_2")] {
            let location = json!({ "directory": "/a" });
            let data = json!({ "id": id, "parentID": parent, "location": location });
            fake.has(&format!("/session/{id}"), json!({ "data": data }));
        }
        let mut sees = fake.talk();
        sees.is_live().await;
        fake.event("session.created", "ses_3", json!({ "parentID": "ses_2" }));
        fake.event("permission.asked", "ses_3", fake.asks("ses_3", "per_3"));
        sees.until(|sees| sees.asked.len() == 1).await;
        Ok(())
    })
}

#[test]
fn an_answer_says_what_became_of_it() -> Tested {
    run(async |fake| {
        let asked = json!([fake.asks(ROOT, "per_1"), fake.asks(ROOT, "per_2")]);
        fake.has("/session/ses_1/permission", json!({ "data": asked }));
        let mut sees = fake.talk();
        sees.is_live().await;
        let path = "POST /session/ses_1/permission/per_1/reply";
        let first = ask("per_1")?;
        let answer = || sees.talk.answer(first.clone(), choice("reject"));
        fake.answers(path, 400, json!({ "message": "no" }));
        assert_eq!(
            answer().await,
            AnswerVerdict::Refused {
                why: "no".to_owned()
            }
        );
        fake.world.borrow_mut().cuts = 1;
        assert_eq!(answer().await, AnswerVerdict::Unknown);
        fake.answers(path, 409, json!({ "message": "late" }));
        assert_eq!(answer().await, AnswerVerdict::TooLate);
        sees.until(|sees| sees.asked.len() == 1).await;

        // Somebody answered in the terminal.
        fake.event("permission.replied", ROOT, json!({ "requestID": "per_2" }));
        let form = json!({ "id": "frm_1", "sessionID": ROOT, "title": "Q",
            "fields": [{ "key": "a", "type": "string" }] });
        fake.raw(&json!({ "type": "form.created", "data": { "form": form } }).to_string());
        sees.until(|sees| sees.asked.len() == 1 && sees.asked[0].id.as_str() == "frm_1")
            .await;
        fake.event("form.cancelled", ROOT, json!({ "id": "frm_1" }));
        sees.until(|sees| sees.asked.is_empty()).await;
        Ok(())
    })
}

/// All is read again when a message changes, and somebody answers meanwhile.
#[test]
fn a_question_stays_while_all_is_read_again() -> Tested {
    run(async |fake| {
        let asked = json!([fake.asks(ROOT, "per_1"), fake.asks(ROOT, "per_2")]);
        fake.has("/session/ses_1/permission", json!({ "data": asked }));
        let mut sees = fake.talk();
        sees.is_live().await;
        let yes = "POST /session/ses_1/permission/per_1/reply";
        fake.answers(yes, 204, Value::Null);

        let held = fake.holds("GET /session/ses_1/form");
        fake.event("session.message.content.updated", ROOT, json!({}));
        held.is_asked().await;
        let answered = sees.talk.answer(ask("per_1")?, choice("once")).await;
        assert_eq!(answered, AnswerVerdict::Taken);
        assert_eq!(paths(&fake), [yes]);
        fake.has("/session/ses_1/permission", json!({ "data": [] }));
        fake.event("session.message.content.updated", ROOT, json!({}));
        held.go_on();
        sees.until(|sees| sees.cuts > 1 && sees.asked.is_empty())
            .await;
        Ok(())
    })
}

/// It asks something that nobody here has read yet.
#[test]
fn a_stop_says_no_to_what_was_not_read() -> Tested {
    run(async |fake| {
        fake.has("/session/active", json!({ "data": { "ses_1": {} } }));
        let asked = json!([fake.asks(ROOT, "per_1")]);
        fake.has("/session/ses_1/permission", json!({ "data": asked }));
        let stop = "POST /session/ses_1/interrupt?resume=true";
        fake.answers(stop, 200, json!({ "interrupted": true }));
        let _held = fake.holds("GET /info");
        let sees = fake.talk();
        assert_eq!(sees.talk.stop().await, Ok(true));
        let no = "POST /session/ses_1/permission/per_1/reply";
        assert_eq!(paths(&fake), [no, stop]);
        assert_eq!(fake.posts()[0].1, json!({ "decision": "reject" }));
        Ok(())
    })
}
