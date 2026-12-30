//! A session whose conversation the first message begins.

use phux_protocol::v2::agent::{About, Detail};
use phux_talk::Work;
use serde_json::{Value, json};

use super::super::log::Log;
use super::super::{Arc, lock};
use super::live;
use super::scene::{Scene, Seen, a_moment, played, seconds};
use crate::server::rights::tests::guest::Tested;
use phux_talk::News;

fn about() -> Value {
    json!({ "provider": "test", "fresh": { "id": "ses_9", "directory": "/work", "agent": "build",
        "model": { "provider": "here", "id": "m" } } })
}

#[test]
fn a_talk_is_offered_before_there_is_a_conversation() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        let session = scene.session_of(&about(), scene.pane).await?;
        assert_eq!(scene.offer(session), Some(json!({})));
        let mut one = scene.person(session)?;
        one.looks().await?;
        a_moment().await;
        let mut far = scene.far()?;
        let with: About = serde_json::from_value(about())?;
        assert_eq!(scene.agent.started(), ["ses_9"]);
        assert_eq!(scene.agent.begun(), [with.fresh.ok_or("no fresh")?]);
        far.news.send(News::Cut(live(Vec::new()))).await?;
        a_moment().await;
        assert_eq!(one.sees()?.last(), Some(&Seen::Cut(live(Vec::new()))));

        // The first message, and then the first record.
        let says = tokio::task::spawn_local(async move {
            if let Some(Work::Tell { done, .. }) = far.works.recv().await {
                drop(done.send(Ok("msg_1".to_owned())));
            }
            far
        });
        assert_eq!(one.tells(1, "Hello").await?, Ok(json!({"entry": "msg_1"})));
        let far = says.await?;
        scene.records(session, "prompt").await?;
        let detail = scene.status(session).detail.ok_or("no detail")?;
        let Detail { about, talk, .. } = serde_json::from_value(detail)?;
        assert_eq!(
            (about.native_id.as_deref(), about.fresh),
            (Some("ses_9"), None)
        );
        assert!(talk.is_some());
        // It is the same one to whoever looks.
        assert!(!far.works.is_closed());
        assert_eq!(one.sees()?, []);
        assert_eq!(scene.agent.started().len(), 1);

        // A talk after that is with one that is there, also in the next process.
        one.guest.leave();
        seconds(31).await;
        let mut other = scene.person(session)?;
        other.looks().await?;
        a_moment().await;
        assert_eq!(scene.agent.started(), ["ses_9", "ses_9"]);
        assert_eq!(scene.agent.begun().len(), 1);
        let io = scene.agents.session(session).ok_or("no session")?;
        let state = lock(&io.log).write()?;
        let read = Log::read(&state, scene.agents.records(), Arc::default())?;
        assert_eq!(read.about().native_id.as_deref(), Some("ses_9"));
        Ok(())
    })
}

/// It goes over an upgrade as it is.
#[test]
fn one_that_did_not_begin_is_carried_so() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        let session = scene.session_of(&about(), scene.pane).await?;
        let io = scene.agents.session(session).ok_or("no session")?;
        let state = lock(&io.log).write()?;
        let read = Log::read(&state, scene.agents.records(), Arc::default())?;
        assert_eq!(read.about(), serde_json::from_value(about())?);
        Ok(())
    })
}

#[test]
fn nobody_can_talk_where_nothing_is_known_to_begin() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        let session = scene
            .session_of(&json!({ "provider": "test" }), scene.pane)
            .await?;
        assert_eq!(scene.offer(session), None);
        let mut wrong = about();
        wrong["fresh"]["directory"] = json!("work");
        let session = scene.session_of(&wrong, scene.pane).await?;
        assert!(scene.agents.session(session).is_none());
        Ok(())
    })
}
