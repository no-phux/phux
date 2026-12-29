//! Talks with an agent that a test plays, in a server without sockets.

mod asks;
mod begins;
mod refuses;
mod scene;

use phux_protocol::v2::talk::{Add, Change, Cut, Entry, Phase, Role, State};
use phux_talk::{News, NoService, Work};
use serde_json::json;

use super::Session;
use super::log::Log;
use super::{Arc, Hears as _, lock};
use crate::server::rights::tests::guest::Tested;
use phux_core::OperationId;
use phux_resource::creator::BlockIo as _;
use scene::{Scene, Seen, a_moment, played, seconds};

fn entry(id: &str, text: &str) -> Entry {
    Entry {
        id: id.to_owned(),
        role: Role::Assistant,
        text: text.to_owned(),
        truncated: false,
        is_final: false,
        queued: false,
        tool: None,
    }
}

/// How it is while the agent is reached, and it said this.
fn live(entries: Vec<Entry>) -> Cut {
    Cut {
        entries,
        older: false,
        state: State {
            phase: Phase::Live,
            ..State::default()
        },
    }
}

fn adds(id: &str, text: &str) -> Change {
    Change::Add(Add {
        id: id.to_owned(),
        text: text.to_owned(),
    })
}

#[test]
fn who_looks_gets_what_is_known_and_then_what_changes() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        let session = scene.session("ses_1").await?;
        assert_eq!(scene.offer(session), Some(json!({})));
        let mut one = scene.person(session)?;
        one.looks().await?;
        assert_eq!(one.sees()?, [Seen::Cut(Cut::default())]);
        a_moment().await;
        let far = scene.far()?;
        assert_eq!(scene.agent.started(), ["ses_1"]);
        let cut = live(vec![entry("a", "Hel")]);
        far.news.send(News::Cut(cut.clone())).await?;
        let changes = vec![adds("a", "lo")];
        far.news.send(News::Changes(changes.clone())).await?;
        a_moment().await;
        assert_eq!(one.sees()?, [Seen::Cut(cut), Seen::Changes(changes)]);

        // Another one gets all of it at once, and then the same.
        let mut other = scene.person(session)?;
        other.looks().await?;
        assert_eq!(other.sees()?, [Seen::Cut(live(vec![entry("a", "Hello")]))]);
        let changes = vec![adds("a", "!")];
        far.news.send(News::Changes(changes.clone())).await?;
        a_moment().await;
        for one in [&mut one, &mut other] {
            assert_eq!(one.sees()?, [Seen::Changes(changes.clone())]);
        }
        assert_eq!(scene.agent.started().len(), 1, "one talk is enough");
        Ok(())
    })
}

#[test]
fn a_talk_ends_a_while_after_the_last_who_looked() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        let session = scene.session("ses_1").await?;
        let mut one = scene.person(session)?;
        one.looks().await?;
        a_moment().await;
        let mut far = scene.far()?;
        far.news.send(News::Cut(live(Vec::new()))).await?;
        seconds(300).await;
        assert!(!far.news.is_closed(), "someone looks");
        one.guest.leave();
        seconds(29).await;
        // One who comes back in time finds it as it was.
        let mut other = scene.person(session)?;
        other.looks().await?;
        assert_eq!(other.sees()?, [Seen::Cut(live(Vec::new()))]);
        seconds(60).await;
        assert!(far.works.try_recv().is_err() && !far.works.is_closed());
        other.guest.leave();
        seconds(29).await;
        assert!(!far.works.is_closed());
        seconds(2).await;
        assert!(far.works.recv().await.is_none(), "it hung up");
        let mut last = scene.person(session)?;
        last.looks().await?;
        assert_eq!(last.sees()?, [Seen::Cut(Cut::default())]);
        a_moment().await;
        assert_eq!(scene.agent.started().len(), 2);
        Ok(())
    })
}

#[test]
fn what_is_told_begins_a_talk_that_nobody_looks_at() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        let session = scene.session("ses_1").await?;
        let mut one = scene.person(session)?;
        let agent = scene.agent.clone();
        let far = tokio::task::spawn_local(async move {
            let mut far = agent.next_far().await;
            let Some(Work::Tell {
                operation,
                text,
                done,
            }) = far.works.recv().await
            else {
                return None;
            };
            // Longer than the talk goes on without anyone.
            seconds(9).await;
            done.send(Ok("msg_1".to_owned())).ok()?;
            Some((operation, text, far))
        });
        let told = one.tells(7, "Hello").await?;
        assert_eq!(told, Ok(json!({"entry": "msg_1"})));
        let (operation, text, far) = far.await?.ok_or("nothing was told")?;
        assert_eq!((operation.as_bytes()[0], &*text), (7, "Hello"));
        seconds(29).await;
        assert!(!far.works.is_closed());
        seconds(2).await;
        assert!(far.works.is_closed());
        Ok(())
    })
}

/// The one that an agent is asked to stop with is not done again: the agent may
/// do something else by then.
#[test]
fn a_stop_that_is_sent_again_gets_the_first_answer() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        let session = scene.session("ses_1").await?;
        let mut one = scene.person(session)?;
        let agent = scene.agent.clone();
        let far = tokio::task::spawn_local(async move {
            let mut far = agent.next_far().await;
            let mut stops = 0;
            while let Some(work) = far.works.recv().await {
                if let Work::Stop { done } = work {
                    stops += 1;
                    drop(done.send(Ok(stops == 1)));
                }
            }
            stops
        });
        assert_eq!(one.stops(1).await?, Ok(json!({"stopped": true})));
        assert_eq!(one.stops(1).await?, Ok(json!({"stopped": true})));
        assert_eq!(one.stops(2).await?, Ok(json!({"stopped": false})));
        // The next server process knows it too.
        let io = scene.agents.session(session).ok_or("no session")?;
        let state = lock(&io.log).write()?;
        let read = Log::read(&state, scene.agents.records(), Arc::default())?;
        let first = lock(&io.log).stopped(OperationId::from_bytes([1; 16]));
        assert_eq!(first, Some(Ok(true)));
        assert_eq!(read.stopped(OperationId::from_bytes([1; 16])), first);
        // It outlasts the talk, and that ends.
        seconds(31).await;
        assert_eq!(far.await?, 2);
        assert_eq!(one.stops(1).await?, Ok(json!({"stopped": true})));
        Ok(())
    })
}

#[test]
fn an_agent_that_is_not_in_front_is_looked_for_while_someone_looks() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        let session = scene.session("ses_1").await?;
        scene.agent.is_found(Err(NoService::NotInFront));
        let mut one = scene.person(session)?;
        one.looks().await?;
        a_moment().await;
        let away = State {
            phase: Phase::Away,
            why: Some(NoService::NotInFront.to_string()),
            ..State::default()
        };
        let seen = one.sees()?;
        assert_eq!(seen.last(), Some(&Seen::Changes(vec![Change::State(away)])));
        assert_eq!(scene.offer(session), Some(json!({})), "it was there once");
        seconds(10).await;
        assert_eq!(one.sees()?, [], "it is said once");
        scene.agent.is_found(Ok(1));
        seconds(3).await;
        let far = scene.far()?;
        far.news.send(News::Cut(live(Vec::new()))).await?;
        a_moment().await;
        assert_eq!(one.sees()?, [Seen::Cut(live(Vec::new()))]);
        // Nobody looks for it when nobody waits for that.
        scene.agent.is_found(Err(NoService::NotInFront));
        assert!(one.stops(1).await?.is_err());
        one.guest.leave();
        a_moment().await;
        let looked = scene.agent.looked();
        seconds(60).await;
        assert_eq!(scene.agent.looked(), looked);
        Ok(())
    })
}

#[test]
fn a_talk_that_breaks_begins_again() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        let session = scene.session("ses_1").await?;
        let mut one = scene.person(session)?;
        one.looks().await?;
        a_moment().await;
        let far = scene.far()?;
        far.news
            .send(News::Cut(live(vec![entry("a", "kept")])))
            .await?;
        a_moment().await;
        one.sees()?;
        drop(far);
        a_moment().await;
        let seen = one.sees()?;
        let [Seen::Changes(changes)] = &seen[..] else {
            return Err(format!("{seen:?}").into());
        };
        assert!(
            matches!(&changes[..], [Change::State(state)] if state.phase == Phase::Away),
            "{changes:?}"
        );
        seconds(3).await;

        // One that will not talk is not asked again and again.
        let far = scene.far()?;
        let refused = Cut {
            state: State {
                phase: Phase::Refused,
                why: Some("it was deleted".to_owned()),
                ..State::default()
            },
            ..Cut::default()
        };
        far.news.send(News::Cut(refused.clone())).await?;
        drop(far);
        a_moment().await;
        assert_eq!(one.sees()?, [Seen::Cut(refused)]);
        let started = scene.agent.started().len();
        seconds(60).await;
        assert_eq!(scene.agent.started().len(), started);
        Ok(())
    })
}

#[test]
fn only_the_newest_session_of_a_pane_can_be_talked_with() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        let first = scene.session("ses_1").await?;
        let mut one = scene.person(first)?;
        one.looks().await?;
        a_moment().await;
        let far = scene.far()?;
        far.news.send(News::Cut(live(Vec::new()))).await?;
        a_moment().await;
        one.sees()?;
        let second = scene.session("ses_2").await?;
        assert_eq!(
            (scene.offer(first), scene.offer(second)),
            (None, Some(json!({})))
        );
        assert!(far.works.is_closed(), "it hung up");
        assert_eq!(one.sees()?, [Seen::Cut(Cut::default())]);
        // The one before is the newest again once this one is over.
        scene.ends(second).await?;
        assert_eq!(
            (scene.offer(first), scene.offer(second)),
            (Some(json!({})), None)
        );
        Ok(())
    })
}

/// As the server process before does, and when the next one does not come.
#[test]
fn a_talk_ends_for_an_upgrade_and_goes_on_if_that_fails() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        let session = scene.session("ses_1").await?;
        let mut one = scene.person(session)?;
        one.looks().await?;
        a_moment().await;
        let far = scene.far()?;
        far.news.send(News::Cut(live(Vec::new()))).await?;
        a_moment().await;
        one.sees()?;
        let io = scene.agents.session(session).ok_or("no session")?;
        let carried = io.carry().await?.ok_or("nothing to carry")?;
        assert!(far.works.is_closed());
        assert!(!String::from_utf8_lossy(&carried.state.bytes).contains("talk"));
        a_moment().await;
        assert_eq!(one.sees()?, [Seen::Cut(Cut::default())]);
        scene.agents.newest_in(scene.pane, None);
        scene.agents.newest_in(scene.pane, Some(session));
        seconds(5).await;
        assert_eq!(scene.agent.started().len(), 1, "it waits");
        let agent = scene.agent.clone();
        let far = tokio::task::spawn_local(async move {
            let mut far = agent.next_far().await;
            if let Some(Work::Tell { done, .. }) = far.works.recv().await {
                drop(done.send(Ok("msg_1".to_owned())));
            }
            far
        });
        let hold = carried.hold;
        tokio::task::spawn_local(async move {
            seconds(1).await;
            drop(hold);
        });
        assert!(one.tells(1, "Hello").await?.is_ok(), "it waited for that");
        far.await?;
        assert_eq!(scene.agent.started().len(), 2);
        Ok(())
    })
}

/// What an upgrade carries is found out anew by the next server process.
#[test]
fn the_next_server_process_looks_for_the_agent_itself() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        let session = scene.session("ses_1").await?;
        let io = scene.agents.session(session).ok_or("no session")?;
        let state = lock(&io.log).write()?;
        let log = Log::read(&state, scene.agents.records(), Arc::default())?;
        assert!(!log.can_be_talked_with());
        let next = super::Agents::new(scene.agents.settings.clone(), scene.agent.clone());
        // Its pane is not there yet.
        scene.agent.is_found(Err(NoService::NotInFront));
        let at = io.port.at();
        let held = next.holds((at.block, at.run), io.port.clone(), log);
        let _held = held.map_err(|why| why.why)?;
        next.newest_in(scene.pane, Some(session));
        a_moment().await;
        let is_offered = |io: &Session<_>| lock(&io.log).can_be_talked_with();
        let io = next.session(session).ok_or("it did not come")?;
        assert!(!is_offered(&io));
        scene.agent.is_found(Ok(1));
        next.newest_in(scene.pane, Some(session));
        a_moment().await;
        assert!(is_offered(&io));
        Ok(())
    })
}

#[test]
fn a_talk_ends_with_its_session_and_the_one_before_goes_on() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        let first = scene.session("ses_1").await?;
        let second = scene.session("ses_2").await?;
        let mut one = scene.person(second)?;
        one.looks().await?;
        a_moment().await;
        let far = scene.far()?;
        scene.closes(second).await?;
        assert!(far.works.is_closed(), "it hung up");
        assert!(matches!(one.sees()?.last(), Some(Seen::Ended(_))));
        assert_eq!(scene.offer(first), Some(json!({})));
        Ok(())
    })
}
