//! What is not told to an agent, each with its word.

use phux_client_core::blocks::Request;
use phux_core::block::{BlockKey, PlaceAt, Why};
use phux_protocol::v2::talk::{Change, MAX_TELL_BYTES, Phase, State};
use phux_talk::{News, NoService, TURNED_OFF, Work};
use serde_json::json;

use super::super::{Hears as _, lock};
use super::scene::{Answered, One, Scene, Seen, a_moment, played};
use crate::server::rights::tests::guest::{LINE, Tested, lease};

/// Nothing was done, and a person hears why.
fn refused(answered: Answered) -> Tested<String> {
    match answered {
        Err((word, why)) if word == "refused" => Ok(why),
        other => Err(format!("{other:?}").into()),
    }
}

/// The words that `tell` and `stop` are refused with.
async fn both(one: &mut One) -> Tested<[String; 2]> {
    let word = |answered: Answered| answered.map_or_else(|(word, _)| word, |_| "done".to_owned());
    Ok([
        word(one.tells(1, "Hello").await?),
        word(one.stops(2).await?),
    ])
}

/// The sentences that both are refused with, which are the same.
async fn sentence(one: &mut One) -> Tested<String> {
    let told = refused(one.tells(1, "Hello").await?)?;
    assert_eq!(refused(one.stops(2).await?)?, told);
    Ok(told)
}

#[test]
fn a_conversation_that_is_over_is_told_nothing() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        let session = scene.session("ses_1").await?;
        scene.ends(session).await?;
        let mut one = scene.person(session)?;
        assert!(sentence(&mut one).await?.contains("has ended"));
        assert_eq!(one.opens().await?, None);
        a_moment().await;
        let seen = one.sees()?;
        assert!(matches!(&seen[..], [Seen::Ended(Some(why))] if why.contains("has ended")));
        assert_eq!(scene.offer(session), None);
        assert!(scene.agent.started().is_empty());
        Ok(())
    })
}

#[test]
fn a_conversation_that_is_not_the_newest_is_told_nothing() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        let first = scene.session("ses_1").await?;
        scene.session("ses_2").await?;
        let mut one = scene.person(first)?;
        assert!(sentence(&mut one).await?.contains("another conversation"));
        assert_eq!(one.opens().await?, None);
        a_moment().await;
        let seen = one.sees()?;
        assert!(matches!(&seen[..], [Seen::Ended(Some(why))] if why.contains("another")));
        assert!(scene.agent.started().is_empty());
        Ok(())
    })
}

/// Who asks looks at a pane that the agent is not in.
#[test]
fn another_pane_is_refused() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        let session = scene.session("ses_1").await?;
        let mut one = scene.person(session)?;
        one.pane = scene.place.block(LINE, scene.place.ours).await?;
        assert!(
            sentence(&mut one)
                .await?
                .contains("does not run in that pane")
        );
        // The session is no pane, and neither is what is not there.
        one.pane = session;
        assert!(
            sentence(&mut one)
                .await?
                .contains("does not run in that pane")
        );
        one.pane = BlockKey::from_bytes([9; 16]);
        assert_eq!(both(&mut one).await?, ["not_found", "not_found"]);
        assert!(scene.agent.started().is_empty());
        Ok(())
    })
}

/// A shell would run what is told to it.
#[test]
fn an_agent_that_is_not_in_front_is_told_nothing() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        let session = scene.session("ses_1").await?;
        scene.agent.is_found(Err(NoService::NotInFront));
        let mut one = scene.person(session)?;
        let why = NoService::NotInFront.to_string();
        assert_eq!(sentence(&mut one).await?, why);
        assert!(scene.agent.started().is_empty());
        Ok(())
    })
}

#[test]
fn another_agent_than_the_one_that_was_read_is_told_nothing() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        let session = scene.session("ses_1").await?;
        let mut one = scene.person(session)?;
        one.looks().await?;
        let mut far = scene.far()?;
        scene.agent.is_found(Ok(2));
        let why = refused(one.tells(1, "Hello").await?)?;
        assert!(why.contains("started again"), "{why}");
        assert!(far.works.recv().await.is_none(), "it hung up");
        // The new one is read by now, and is told what comes next.
        let mut far = scene.far()?;
        let hears = tokio::task::spawn_local(async move {
            if let Some(Work::Tell { done, .. }) = far.works.recv().await {
                drop(done.send(Ok("msg_1".to_owned())));
            }
        });
        assert_eq!(one.tells(2, "Hello").await?, Ok(json!({"entry": "msg_1"})));
        hears.await?;
        Ok(())
    })
}

#[test]
fn an_agent_with_no_server_or_one_of_its_own_is_only_seen_in_its_pane() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        for (no, offer) in [
            (NoService::NoApi, None),
            (
                NoService::Private,
                Some(json!({"why": NoService::Private.to_string()})),
            ),
        ] {
            scene.agent.is_found(Err(no));
            let session = scene.session("ses_1").await?;
            assert_eq!(scene.offer(session), offer);
            let mut one = scene.person(session)?;
            assert_eq!(sentence(&mut one).await?, no.to_string());
            assert_eq!(one.opens().await?, None);
            a_moment().await;
            assert_eq!(one.sees()?, [Seen::Ended(Some(no.to_string()))]);
        }
        Ok(())
    })
}

/// Nobody can say which conversation of the agent it is.
#[test]
fn a_session_without_a_name_of_its_agent_offers_nothing() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        let about = json!({"provider": "test"});
        let session = scene.session_of(&about, scene.pane).await?;
        assert_eq!(scene.offer(session), None);
        let mut one = scene.person(session)?;
        assert_eq!(sentence(&mut one).await?, NoService::NoApi.to_string());
        assert_eq!(scene.agent.looked(), 0);
        Ok(())
    })
}

#[test]
fn nothing_and_too_much_are_not_told() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        let session = scene.session("ses_1").await?;
        let mut one = scene.person(session)?;
        for text in ["", " \n\t "] {
            let why = refused(one.tells(1, text).await?)?;
            assert!(why.contains("nothing to say"), "{why}");
        }
        let long = "x".repeat(MAX_TELL_BYTES + 1);
        let why = refused(one.tells(1, &long).await?)?;
        assert!(why.contains("64 KiB"), "{why}");
        assert!(scene.agent.started().is_empty());
        Ok(())
    })
}

/// It has what the pane never showed, such as what the agent thinks and what
/// was said before.
#[test]
fn who_may_only_look_gets_no_conversation() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        let session = scene.session("ses_1").await?;
        let mut one = scene.one(&["observe@global"], session)?;
        assert_eq!(one.opens().await?.as_deref(), Some("not_allowed"));
        assert_eq!(both(&mut one).await?, ["not_allowed", "not_allowed"]);
        // Nor does one that says itself that it only looks.
        let owner = crate::policy::ConnectionGrant::owner();
        one.guest = scene.place.join_as(&owner, true);
        assert_eq!(one.opens().await?.as_deref(), Some("not_allowed"));
        assert_eq!(both(&mut one).await?, ["not_allowed", "not_allowed"]);
        assert!(scene.agent.started().is_empty());
        Ok(())
    })
}

/// Whoever may type into the session alone may not type into its pane.
#[test]
fn it_takes_the_pane_as_well_as_the_session() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        let session = scene.session("ses_1").await?;
        let theirs = format!("observe,input@resource:{session}");
        let mut one = scene.one(&[&theirs, "observe@global"], session)?;
        assert_eq!(one.opens().await?.as_deref(), Some("not_allowed"));
        assert_eq!(both(&mut one).await?, ["not_allowed", "not_allowed"]);
        let pane = format!("observe,input@resource:{}", scene.pane);
        let mut one = scene.one(&[&pane, "observe@global"], session)?;
        assert_eq!(one.opens().await?.as_deref(), Some("not_allowed"));
        assert_eq!(both(&mut one).await?, ["not_allowed", "not_allowed"]);
        let mut one = scene.one(&[&theirs, &pane], session)?;
        assert_eq!(one.opens().await?, None);
        Ok(())
    })
}

/// What goes to the agent this way is typed for it as well.
#[test]
fn while_another_has_the_keyboard_of_the_pane_nothing_is_told() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        let session = scene.session("ses_1").await?;
        let mut holds = scene.person(session)?;
        let pane = holds.guest.here(scene.pane);
        holds
            .guest
            .ask(|id| lease(pane, id))
            .await?
            .map_err(|no| no.message)?;
        let mut one = scene.person(session)?;
        assert_eq!(both(&mut one).await?, ["held", "held"]);
        assert!(scene.agent.started().is_empty());
        // Whoever has it goes on, and all others may look.
        assert_eq!(one.opens().await?, None);
        let agent = scene.agent.clone();
        tokio::task::spawn_local(async move {
            let mut far = agent.next_far().await;
            while let Some(work) = far.works.recv().await {
                match work {
                    Work::Tell { done, .. } => drop(done.send(Ok("msg_1".to_owned()))),
                    Work::Stop { done } => drop(done.send(Ok(true))),
                    Work::Answer { .. } => {}
                }
            }
        });
        assert_eq!(both(&mut holds).await?, ["done", "done"]);
        holds.guest.leave();
        a_moment().await;
        assert_eq!(both(&mut one).await?, ["done", "done"]);
        Ok(())
    })
}

/// The conversation is gone with the pane, though the session itself stays.
#[test]
fn who_loses_the_pane_loses_the_conversation() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        let session = scene.session("ses_1").await?;
        let theirs = format!("observe,input@resource:{session}");
        let pane = format!("observe,input@session:{}", scene.place.ours);
        let mut one = scene.one(&[&theirs, &pane], session)?;
        one.looks().await?;
        one.sees()?;
        let at = PlaceAt::Detached {
            session: scene.place.theirs,
            why: Why::Hidden,
        };
        let moved = scene.owner().apply(&Request::place(scene.pane, at)).await?;
        moved.map_err(|no| no.message)?;
        a_moment().await;
        assert_eq!(one.sees()?.last(), Some(&Seen::Ended(None)));
        assert_eq!(both(&mut one).await?, ["not_found", "not_found"]);
        Ok(())
    })
}

/// One that is only read says so, and is not even started to be told something.
#[test]
fn an_agent_that_is_only_read_is_told_nothing() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        *lock(&scene.agent.is_mute) = true;
        let session = scene.session("ses_1").await?;
        assert_eq!(scene.offer(session), Some(json!({ "can": [] })));
        let mut one = scene.person(session)?;
        assert!(sentence(&mut one).await?.contains("only reads"));
        assert!(scene.agent.started().is_empty());
        one.looks().await?;
        a_moment().await;
        assert_eq!(scene.agent.started(), ["ses_1"]);
        Ok(())
    })
}

/// The plugin's program and the look for another one both say why it is over.
/// Whichever is first, a person hears what they can do something about.
#[test]
fn who_reads_with_a_plugin_that_is_turned_off_hears_just_that() -> Tested {
    let off = || {
        let phase = Phase::Refused;
        let why = Some(TURNED_OFF.to_owned());
        let state = State {
            phase,
            why,
            ..State::default()
        };
        vec![Change::State(state)]
    };
    for program_is_first in [true, false] {
        played(async {
            let scene = Scene::new().await?;
            *lock(&scene.agent.is_mute) = true;
            let session = scene.session("ses_1").await?;
            let mut one = scene.person(session)?;
            one.looks().await?;
            a_moment().await;
            let far = scene.far()?;
            one.sees()?;
            if program_is_first {
                far.news.send(News::Changes(off())).await?;
                drop(far);
                a_moment().await;
                assert_eq!(one.sees()?, [Seen::Changes(off())]);
                scene.turns_off().await;
            } else {
                scene.turns_off().await;
                assert_eq!(one.sees()?, [Seen::Changes(off())]);
                drop(far.news.send(News::Changes(off())).await);
                a_moment().await;
            }
            assert_eq!(one.sees()?, [], "it is said once");
            assert_eq!(scene.offer(session), None);
            Ok(())
        })?;
    }
    Ok(())
}

/// A plugin came or went.
#[test]
fn agents_are_looked_for_again_when_others_can_be_reached() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        scene.agent.is_found(Err(NoService::NoApi));
        let session = scene.session("ses_1").await?;
        assert_eq!(scene.offer(session), None);
        scene.agent.is_found(Ok(1));
        scene.agents.may_be_reached();
        a_moment().await;
        assert_eq!(scene.offer(session), Some(json!({})));
        Ok(())
    })
}
