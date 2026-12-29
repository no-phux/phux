//! A session that is not there before the first message.

use phux_protocol::v2::talk::{Cut, Phase};
use phux_resource::creator::CallFailed;
use serde_json::{Value, json};

use crate::Tested;

use super::does::{FIRST, FIRST_ID, paths, refused};
use super::fake::{Fake, ROOT, run};
use super::user;

const MAKE: &str = "POST /session";
const SAY: &str = "POST /session/ses_1/prompt";
const REMOVE: &str = "DELETE /session/ses_1";

/// What it has when somebody looks for whether anything was said there.
fn holds(fake: &Fake, messages: &Value) {
    fake.has(
        "/session/ses_1/message?limit=1",
        json!({ "data": messages, "cursor": {} }),
    );
}

/// It is there, reached and empty, and says what will run.
fn is_empty(cut: &Cut) -> bool {
    let state = &cut.state;
    cut.entries.is_empty()
        && !cut.older
        && !state.busy
        && state.phase == Phase::Live
        && state.agent.as_deref() == Some("build")
        && state.model.as_deref() == Some("m (high)")
}

#[test]
fn the_first_message_begins_it() -> Tested {
    run(async |mut fake| {
        fake.is_fresh();
        let mut sees = fake.talk();
        sees.is_live().await;
        assert!(is_empty(&sees.cut), "{:?}", sees.cut);
        assert!(sees.cut.state.title.is_none() && sees.asked.is_empty());
        assert_eq!(sees.talk.stop().await, Ok(false));
        assert!(fake.posts().is_empty());

        fake.says(json!([user(FIRST_ID, "one")]));
        let told = sees.talk.tell(FIRST, "one".to_owned()).await;
        assert_eq!(told?, FIRST_ID);
        // It has no field but these: OpenCode takes rights there too.
        let made = json!({ "id": ROOT, "location": { "directory": "/work" }, "agent": "build",
            "model": { "providerID": "here", "id": "m", "variant": "high" } });
        let said = json!({ "id": FIRST_ID, "text": "one" });
        assert_eq!(fake.posts(), [(MAKE.into(), made), (SAY.into(), said)]);
        sees.until(|sees| sees.texts() == ["one"]).await;
        assert_eq!(sees.cut.state.title.as_deref(), Some("A talk"));

        // Once it is there it is one as any other.
        let again = sees.talk.tell(FIRST, "one".to_owned()).await;
        assert_eq!(again?, FIRST_ID);
        assert_eq!(paths(&fake), [MAKE, SAY, SAY]);
        fake.world.borrow_mut().answers.remove("GET /session/ses_1");
        fake.event("session.deleted", ROOT, json!({}));
        sees.until(|sees| sees.phase() == Phase::Refused).await;
        assert_eq!(sees.why(), "this session is not there any more");
        Ok(())
    })
}

/// Its answer is lost, and it is there all the same.
#[test]
fn it_is_begun_again_until_that_is_known() -> Tested {
    run(async |mut fake| {
        fake.is_fresh();
        let sees = fake.talk();
        fake.world.borrow_mut().cuts = 2;
        let told = sees.talk.tell(FIRST, "one".to_owned()).await;
        assert_eq!(told?, FIRST_ID);
        assert_eq!(paths(&fake), [MAKE, MAKE, MAKE, SAY]);

        // Nobody can say so when it goes on.
        fake.is_fresh();
        let sees = fake.talk();
        tokio::time::pause();
        fake.world.borrow_mut().cuts = usize::MAX;
        let unknown = sees.talk.tell(FIRST, "one".to_owned()).await;
        assert!(
            matches!(unknown, Err(CallFailed::Unknown { .. })),
            "{unknown:?}"
        );
        Ok(())
    })
}

/// Somebody else makes it, as the agent's own terminal program may.
#[test]
fn one_that_begins_elsewhere_is_read() -> Tested {
    run(async |mut fake| {
        fake.is_fresh();
        let mut sees = fake.talk();
        sees.is_live().await;
        fake.says(json!([user("msg_1", "typed")]));
        let there = json!({ "data": { "id": ROOT, "title": "Typed", "agent": "plan" } });
        fake.has("/session/ses_1", there);
        fake.event("session.created", ROOT, json!({}));
        sees.until(|sees| sees.texts() == ["typed"]).await;
        assert_eq!(sees.cut.state.agent.as_deref(), Some("plan"));
        assert!(fake.posts().is_empty());
        Ok(())
    })
}

#[test]
fn what_is_refused_leaves_no_session() -> Tested {
    run(async |mut fake| {
        fake.is_fresh();
        holds(&fake, &json!([]));
        let mut sees = fake.talk();
        sees.is_live().await;
        let no = |why: &str| json!({ "message": why });
        fake.answers(MAKE, 400, no("no such model"));
        let told = sees.talk.tell(FIRST, "one".to_owned()).await;
        assert_eq!(refused(told), "no such model");
        assert_eq!(paths(&fake), [MAKE]);

        fake.world.borrow_mut().answers.remove(MAKE);
        fake.answers(SAY, 404, no("the directory is gone"));
        let told = sees.talk.tell(FIRST, "one".to_owned()).await;
        assert_eq!(refused(told), "the directory is gone");
        assert_eq!(paths(&fake), [MAKE, MAKE, SAY, REMOVE]);

        // It is as it was before, and another message begins it.
        sees.until(|sees| sees.cuts > 1 && is_empty(&sees.cut))
            .await;
        fake.world.borrow_mut().answers.remove(SAY);
        let told = sees.talk.tell(FIRST, "one".to_owned()).await;
        assert_eq!(told?, FIRST_ID);
        assert_eq!(paths(&fake)[4..], [MAKE, SAY]);
        Ok(())
    })
}

/// The person has typed something there meanwhile.
#[test]
fn what_somebody_said_in_it_stays() -> Tested {
    run(async |mut fake| {
        fake.is_fresh();
        fake.answers(SAY, 409, json!({ "message": "no" }));
        let waits =
            json!({ "data": [{ "id": "msg_1", "type": "user", "payload": { "text": "a" } }] });
        for (messages, inbox) in [
            (json!([user("msg_1", "typed")]), json!({ "data": [] })),
            (json!([]), waits),
        ] {
            holds(&fake, &messages);
            fake.has("/session/ses_1/inbox", inbox);
            let sees = fake.talk();
            assert_eq!(refused(sees.talk.tell(FIRST, "one".to_owned()).await), "no");
            assert!(!paths(&fake).contains(&REMOVE.to_owned()));
        }
        Ok(())
    })
}
