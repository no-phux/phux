//! A talk with a service that is not `OpenCode` but answers as it does.

#![expect(clippy::indexing_slicing, reason = "a test may panic")]

mod begins;
mod does;
mod fake;

use phux_protocol::v2::talk::{MAX_ENTRIES, Phase, Role};
use serde_json::{Value, json};

use crate::Tested;

use self::fake::{Fake, PASSWORD, ROOT, run};

fn user(id: &str, text: &str) -> Value {
    json!({ "id": id, "type": "user", "text": text })
}

fn assistant(id: &str, text: &str, time: Value) -> Value {
    let mut message = json!({ "id": id, "type": "assistant", "agent": "build",
        "model": { "id": "m" }, "content": [{ "type": "text", "text": text }] });
    message["time"] = time;
    message
}

/// The agent writes a part of its message `id`.
fn writes(fake: &Fake, id: &str, what: &str, mut data: Value) {
    data["assistantMessageID"] = json!(id);
    data["ordinal"] = json!(0);
    fake.event(&format!("session.text.{what}"), ROOT, data);
}

#[test]
fn a_talk_is_read_and_followed() -> Tested {
    run(async |fake| {
        fake.says(json!([
            assistant("msg_2", "one two", json!({ "created": 1 })),
            { "id": "msg_x", "type": "user", "text": 7 },
            { "id": "msg_y", "type": "something-new" },
            user("msg_1", "count")
        ]));
        fake.has(
            "/session/active",
            json!({ "data": { "ses_1": { "type": "running" } } }),
        );
        let waits = json!([
            { "id": "msg_1", "type": "user", "payload": { "text": "count" } },
            { "id": "msg_3", "type": "user", "payload": { "text": "later" } },
            { "id": "msg_4", "type": "compaction", "payload": {} }
        ]);
        fake.has("/session/ses_1/inbox", json!({ "data": waits }));
        let mut sees = fake.talk();
        sees.is_live().await;
        assert_eq!(sees.news, ["cut", "questions"]);
        assert_eq!(sees.texts(), ["count", "one two", "[later]"]);
        let state = sees.cut.state.clone();
        assert!(state.busy);
        let about = [state.title, state.agent, state.model];
        assert_eq!(
            about,
            ["A talk", "build", "m"].map(|text| Some(text.to_owned()))
        );

        // The stream still brings what was read, and what cannot be read.
        writes(&fake, "msg_2", "delta", json!({ "delta": " two" }));
        writes(&fake, "msg_2", "delta", json!({ "delta": " three" }));
        writes(&fake, "msg_2", "delta", json!({ "delta": 3 }));
        fake.raw("not JSON");
        sees.until(|sees| sees.texts()[1] == "one two three").await;
        assert!(!sees.cut.entries[1].is_final);
        writes(
            &fake,
            "msg_2",
            "ended",
            json!({ "text": "one, two, three" }),
        );
        fake.event(
            "session.inbox.delivered",
            ROOT,
            json!({ "inboxID": "msg_3" }),
        );
        fake.event("session.execution.succeeded", ROOT, json!({}));
        fake.event("session.renamed", ROOT, json!({ "title": "Numbers" }));
        sees.until(|sees| sees.cut.state.title.as_deref() == Some("Numbers"))
            .await;
        assert_eq!(sees.texts(), ["count", "one, two, three", "later"]);
        assert!(!sees.cut.state.busy && sees.cut.entries[1].is_final);
        assert_eq!(sees.cuts, 1);
        assert!(fake.posts().is_empty());
        Ok(())
    })
}

#[test]
fn what_waits_may_be_taken_before_anybody_saw_it() -> Tested {
    run(async |fake| {
        let mut sees = fake.talk();
        sees.is_live().await;
        fake.has(
            "/session/ses_1/message/msg_1",
            json!({ "data": user("msg_1", "seen") }),
        );
        fake.event(
            "session.inbox.delivered",
            ROOT,
            json!({ "inboxID": "msg_1" }),
        );
        fake.event(
            "session.inbox.delivered",
            ROOT,
            json!({ "inboxID": "msg_gone" }),
        );
        for id in ["msg_2", "msg_3"] {
            let item = json!({ "type": "user", "payload": { "text": id }, "delivery": "steer" });
            let data = json!({ "inboxID": id, "item": item });
            fake.event("session.inbox.enqueued", ROOT, data);
        }
        fake.event(
            "session.inbox.cancelled",
            ROOT,
            json!({ "inboxID": "msg_2" }),
        );
        sees.until(|sees| sees.texts() == ["seen", "[msg_3]"]).await;
        Ok(())
    })
}

/// Some events say only that there is something, and a step may miss.
#[test]
fn the_newest_are_read_when_an_event_does_not_say_them() -> Tested {
    run(async |fake| {
        let first = user("msg_1", "a");
        fake.says(json!([first]));
        let mut sees = fake.talk();
        sees.is_live().await;
        let idle = json!({ "id": "msg_2", "type": "idle", "outcome": "interrupted" });
        fake.says(json!([idle, first]));
        fake.event("session.execution.interrupted", ROOT, json!({}));
        sees.until(|sees| sees.texts() == ["a", "Interrupted"])
            .await;
        assert_eq!(sees.cuts, 1);

        // A number is missing between the two.
        let number = |seq: u32| {
            let event = json!({ "type": "session.viewed", "data": { "sessionID": ROOT },
                "durable": { "seq": seq } });
            fake.raw(&event.to_string());
        };
        fake.says(json!([user("msg_3", "missed"), idle, first]));
        number(4);
        number(6);
        sees.until(|sees| sees.texts() == ["a", "Interrupted", "missed"])
            .await;

        // These are not the ones that were there, so all begins anew.
        fake.says(json!([user("msg_9", "z")]));
        fake.event("session.revert.committed", ROOT, json!({ "to": "msg_1" }));
        sees.until(|sees| sees.texts() == ["z"]).await;
        assert_eq!(sees.cuts, 2);
        Ok(())
    })
}

#[test]
fn a_person_went_back() -> Tested {
    run(async |fake| {
        let messages = [user("msg_3", "c"), user("msg_2", "b"), user("msg_1", "a")];
        fake.says(json!(messages));
        let session = json!({ "id": ROOT, "revert": { "messageID": "msg_2" } });
        fake.has("/session/ses_1", json!({ "data": session }));
        let mut sees = fake.talk();
        sees.is_live().await;
        assert_eq!(sees.texts(), ["a"]);
        Ok(())
    })
}

#[test]
fn a_long_talk_is_read_from_its_end() -> Tested {
    run(async |fake| {
        let page = |from: usize| {
            let ids = (from..from + 20).rev();
            ids.map(|id| user(&format!("msg_{id}"), &id.to_string()))
                .collect::<Vec<_>>()
        };
        let next = |number: usize| json!({ "next": format!("c/{number}") });
        let first = json!({ "data": page(400), "cursor": next(1) });
        fake.has("/session/ses_1/message?order=desc&limit=20", first);
        for number in 1..20 {
            let path = format!("/session/ses_1/message?cursor=c%2F{number}&limit=20");
            let page = json!({ "data": page(400 - 20 * number), "cursor": next(number + 1) });
            fake.has(&path, page);
        }
        let mut sees = fake.talk();
        sees.is_live().await;
        assert!(sees.cut.older);
        assert_eq!(sees.cut.entries.len(), MAX_ENTRIES);
        let texts = sees.texts();
        assert_eq!((texts[0].as_str(), texts[199].as_str()), ("220", "419"));
        Ok(())
    })
}

/// One message is larger than all that phux takes. The others are there.
#[test]
fn a_message_that_is_too_large_hides_only_the_older() -> Tested {
    run(async |fake| {
        let page = |data: Vec<Value>| json!({ "data": data, "cursor": { "next": "c" } });
        let large = page(vec![user("msg_1", &"x".repeat(33 * 1024 * 1024))]);
        for path in [
            "order=desc&limit=20",
            "order=desc&limit=5",
            "cursor=c&limit=1",
        ] {
            fake.has(&format!("/session/ses_1/message?{path}"), large.clone());
        }
        let small = page(vec![user("msg_2", "small")]);
        fake.has("/session/ses_1/message?order=desc&limit=1", small);
        let mut sees = fake.talk();
        sees.is_live().await;
        assert_eq!(
            sees.texts(),
            ["A message here is too large to be shown", "small"]
        );
        assert!(sees.cut.older && sees.cut.entries[0].truncated);
        assert_eq!(sees.cut.entries[0].role, Role::System);
        Ok(())
    })
}

/// A message with large pictures, which is read again when a turn is stopped.
#[test]
fn a_page_that_is_too_large_ends_nothing() -> Tested {
    run(async |fake| {
        let first = user("msg_1", "a");
        fake.says(json!([first]));
        fake.has(
            "/session/ses_1/permission",
            json!({ "data": [fake.asks(ROOT, "per_1")] }),
        );
        let mut sees = fake.talk();
        sees.is_live().await;
        assert!(sees.asked[0].answerable);

        let page = |data: Value, next: &str| json!({ "data": data, "cursor": { "next": next } });
        let path = |ask: &str| format!("/session/ses_1/message?{ask}");
        let newest = path("order=desc&limit=20");
        let large = page(json!([user("msg_x", &"x".repeat(33 * 1024 * 1024))]), "c");
        fake.has(&newest, large.clone());
        let idle = |id: &str| json!({ "id": id, "type": "idle", "outcome": "interrupted" });
        fake.has(
            &path("order=desc&limit=5"),
            page(json!([idle("msg_2")]), "d"),
        );
        fake.has(
            &path("cursor=d&limit=5"),
            json!({ "data": [first], "cursor": {} }),
        );
        fake.event("session.execution.interrupted", ROOT, json!({}));
        sees.until(|sees| sees.texts() == ["a", "Interrupted"])
            .await;
        fake.has(
            &path("order=desc&limit=5"),
            page(json!([idle("msg_3"), idle("msg_2")]), "d"),
        );
        fake.event("session.shell.ended", ROOT, json!({}));
        sees.until(|sees| sees.texts().len() == 3).await;
        assert_eq!((sees.cuts, sees.asked.len()), (1, 1));
        assert!(sees.news[2..].iter().all(|news| *news == "changes"));
        // It is not fetched again each time.
        let asked = format!("GET {newest}");
        let gets = fake.world.borrow().gets.clone();
        assert_eq!(gets.iter().filter(|get| **get == asked).count(), 2);

        // Of one message that is itself too large only what follows is there.
        fake.has(&path("order=desc&limit=5"), large.clone());
        fake.has(
            &path("order=desc&limit=1"),
            page(json!([idle("msg_4")]), "e"),
        );
        fake.has(&path("cursor=e&limit=1"), large);
        fake.event("session.shell.ended", ROOT, json!({}));
        let hidden = "A message here is too large to be shown";
        sees.until(|sees| sees.texts() == [hidden, "Interrupted"])
            .await;
        assert_eq!(sees.cuts, 2);
        fake.has(
            &path("order=desc&limit=1"),
            page(json!([idle("msg_5")]), "f"),
        );
        fake.has(&path("cursor=f&limit=1"), page(json!([idle("msg_4")]), "e"));
        fake.event("session.shell.ended", ROOT, json!({}));
        sees.until(|sees| sees.texts().len() == 3).await;
        assert_eq!((sees.cuts, sees.phase()), (2, Phase::Live));
        Ok(())
    })
}

#[test]
fn a_service_that_starts_again_is_found_again() -> Tested {
    run(async |mut fake| {
        fake.says(json!([user("msg_1", "a")]));
        let asked = json!([fake.asks(ROOT, "per_1")]);
        fake.has("/session/ses_1/permission", json!({ "data": asked }));
        let mut sees = fake.talk();
        sees.is_live().await;
        assert_eq!(sees.asked.len(), 1);

        fake.stop()?;
        sees.until(|sees| sees.phase() == Phase::Away).await;
        assert!(sees.asked.is_empty());
        assert_eq!(sees.news[2..], ["questions", "changes"]);
        assert_eq!(sees.texts(), ["a"]);
        sees.until(|sees| sees.why() == "OpenCode's background service is not running")
            .await;

        fake.has("/session/ses_1/permission", json!({ "data": [] }));
        fake.says(json!([user("msg_2", "b"), user("msg_1", "a")]));
        fake.start("another").await?;
        sees.is_live().await;
        assert_eq!(sees.texts(), ["a", "b"]);
        assert_eq!(sees.cuts, 2);
        assert!(sees.cut.state.why.is_none());

        // The stream alone ends when somebody reads too slowly.
        fake.hang_up();
        sees.is_live().await;
        assert_eq!(sees.cuts, 3);
        Ok(())
    })
}

#[test]
fn a_password_that_does_not_fit_is_no_end() -> Tested {
    run(async |fake| {
        fake.world.borrow_mut().password = "another".to_owned();
        let mut sees = fake.talk();
        sees.until(|sees| sees.phase() == Phase::Away).await;
        assert_eq!(sees.why(), "OpenCode does not take phux's password");
        fake.world.borrow_mut().password = PASSWORD.to_owned();
        sees.is_live().await;
        Ok(())
    })
}

#[test]
fn a_session_that_is_gone_is_the_end() -> Tested {
    run(async |fake| {
        let mut sees = fake.talk();
        sees.is_live().await;
        fake.event("session.deleted", ROOT, json!({}));
        sees.until(|sees| sees.phase() == Phase::Refused).await;
        assert_eq!(sees.why(), "this session is not there any more");

        fake.world.borrow_mut().answers.remove("GET /session/ses_1");
        let mut sees = fake.talk();
        sees.until(|sees| sees.phase() == Phase::Refused).await;
        assert_eq!(sees.news, ["cut"]);
        Ok(())
    })
}

#[test]
fn another_opencode_is_refused() -> Tested {
    run(async |fake| {
        for (status, answer, version) in [
            (404, json!({}), "1"),
            (200, json!({ "version": "3.0.0" }), "3.0.0"),
        ] {
            fake.answers("GET /info", status, answer);
            let mut sees = fake.talk();
            sees.until(|sees| sees.phase() == Phase::Refused).await;
            let why = format!("phux talks with OpenCode 2, and this is OpenCode {version}");
            assert_eq!(sees.why(), why);
        }
        fake.answers("GET /info", 200, json!("text"));
        let mut sees = fake.talk();
        sees.until(|sees| sees.phase() == Phase::Away).await;
        assert_eq!(sees.why(), "phux does not understand this OpenCode");
        Ok(())
    })
}
