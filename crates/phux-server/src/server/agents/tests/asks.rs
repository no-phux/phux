//! What an agent asks: under which number, who hears it, and how often it is
//! counted.

use phux_protocol::v2::talk::{Change, State};
use phux_resource::creator::{AnswerVerdict, AskForm, AskId};
use phux_talk::{Far, News, NoService, Question, Work};

use super::live;
use super::scene::{One, Scene, a_moment, played, seconds};
use crate::server::rights::tests::guest::{Tested, lease};

fn question(id: &str, title: &str) -> Tested<Question> {
    Ok(Question {
        id: AskId::new(id)?,
        title: title.to_owned(),
        body: None,
        form: AskForm::Confirm,
        answerable: true,
    })
}

/// The owner looks, as only a person may answer.
async fn looks(scene: &Scene) -> Tested<(One, Far)> {
    let session = scene.session("ses_1").await?;
    let mut one = scene.person(session)?;
    one.guest = scene.owner();
    one.looks().await?;
    let far = scene.far()?;
    far.news.send(News::Cut(live(Vec::new()))).await?;
    Ok((one, far))
}

async fn asks(far: &Far, all: &[(&str, &str)]) -> Tested {
    let all = all.iter().map(|(id, title)| question(id, title));
    let all = all.collect::<Tested<Vec<_>>>()?;
    far.news.send(News::Questions(all)).await?;
    a_moment().await;
    Ok(())
}

/// Answer what the agent is asked next, and say which question it was.
async fn judges(far: &mut Far, verdict: AnswerVerdict) -> Option<String> {
    let Some(Work::Answer { ask, done, .. }) = far.works.recv().await else {
        return None;
    };
    done.send(verdict).ok()?;
    Some(ask.as_str().to_owned())
}

#[test]
fn the_number_of_a_question_only_grows() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        let (mut one, far) = looks(&scene).await?;
        asks(&far, &[("a", "May it?"), ("b", "Which?")]).await?;
        let first = one.asks();
        let [(_, a), (_, b)] = first[..] else {
            return Err(format!("{first:?}").into());
        };
        assert!(b > a && a > 1_000_000_000_000, "it counts from the clock");
        // The same again is no news.
        asks(&far, &[("a", "May it?"), ("b", "Which?")]).await?;
        assert_eq!(one.asks(), first);
        // One that changed has another number, and so has one that came back.
        asks(&far, &[("a", "May it now?")]).await?;
        assert_eq!(one.asks(), [("a".to_owned(), b + 1)]);
        asks(&far, &[("a", "May it now?"), ("b", "Which?")]).await?;
        assert_eq!(one.asks()[1], ("b".to_owned(), b + 2));
        assert_eq!(one.answers("a", a).await?, "TooLate");

        // The agent is away for a moment.
        far.news.send(News::Questions(Vec::new())).await?;
        let away = State::default();
        far.news
            .send(News::Changes(vec![Change::State(away)]))
            .await?;
        a_moment().await;
        assert_eq!(one.asks(), []);
        asks(&far, &[("a", "May it now?")]).await?;
        assert_eq!(one.asks(), [("a".to_owned(), b + 3)]);

        // The talk ends, and another one begins.
        let session = one.session;
        one.guest.leave();
        seconds(31).await;
        let mut one = scene.person(session)?;
        one.guest = scene.owner();
        assert_eq!(one.asks(), []);
        one.looks().await?;
        let far = scene.far()?;
        asks(&far, &[("a", "May it now?")]).await?;
        assert_eq!(one.asks(), [("a".to_owned(), b + 4)]);
        assert_eq!(one.answers("a", b + 3).await?, "TooLate");
        Ok(())
    })
}

#[test]
fn an_answer_goes_to_the_agent_once() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        let (mut one, mut far) = looks(&scene).await?;
        asks(&far, &[("a", "May it?")]).await?;
        let (_, revision) = one.asks()[0].clone();
        // It does not take the first one.
        let judged = async {
            let why = "try again".to_owned();
            let refused = AnswerVerdict::Refused { why };
            let first = judges(&mut far, refused).await;
            (first, judges(&mut far, AnswerVerdict::Taken).await)
        };
        let answered = async {
            let first = one.answers("a", revision).await?;
            Tested::Ok((first, one.answers("a", revision).await?))
        };
        let (judged, answered) = tokio::join!(judged, answered);
        let a = || Some("a".to_owned());
        assert_eq!(judged, (a(), a()));
        assert_eq!(answered?, ("Refused".to_owned(), "Taken".to_owned()));
        a_moment().await;
        assert_eq!(one.asks(), []);
        // The agent may not know yet that it has its answer.
        asks(&far, &[("a", "May it?")]).await?;
        assert_eq!(one.asks(), []);
        asks(&far, &[]).await?;
        asks(&far, &[("a", "May it?")]).await?;
        assert_eq!(one.asks().len(), 1, "it asks anew");
        Ok(())
    })
}

#[test]
fn an_answer_is_refused_while_another_has_the_keyboard() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        let (mut one, mut far) = looks(&scene).await?;
        asks(&far, &[("a", "May it?")]).await?;
        let (_, revision) = one.asks()[0].clone();
        let mut holds = scene.person(one.session)?;
        let pane = holds.guest.here(scene.pane);
        let held = holds.guest.ask(|id| lease(pane, id)).await?;
        held.map_err(|no| no.message)?;
        assert_eq!(one.answers("a", revision).await?, "held");
        assert!(far.works.try_recv().is_err());
        // Who types into a pane is not yet the person that it asks.
        assert_eq!(holds.answers("a", revision).await?, "Refused");
        assert!(far.works.try_recv().is_err());
        Ok(())
    })
}

/// The records say only that it waits, so the agent is asked for what.
#[test]
fn a_question_is_read_though_nobody_looks() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        let session = scene.session("ses_1").await?;
        scene.records(session, "prompt").await?;
        assert_eq!(scene.agent.started().len(), 0, "it only works");
        scene.records(session, "ask").await?;
        let mut far = scene.far()?;
        far.news.send(News::Cut(live(Vec::new()))).await?;
        asks(&far, &[("a", "Which colour?")]).await?;
        let mut one = scene.person(session)?;
        one.guest = scene.owner();
        // However long the person takes.
        seconds(300).await;
        let (_, revision) = one.asks()[0].clone();
        let judged = judges(&mut far, AnswerVerdict::Taken);
        let (judged, answered) = tokio::join!(judged, one.answers("a", revision));
        assert_eq!((judged.as_deref(), &*answered?), (Some("a"), "Taken"));
        assert_eq!(one.asks(), []);
        // It goes on, and nobody wants the line any more.
        scene.records(session, "prompt").await?;
        seconds(29).await;
        assert!(!far.works.is_closed());
        seconds(2).await;
        assert!(far.works.is_closed(), "it hung up");
        assert_eq!(scene.agent.started().len(), 1);
        Ok(())
    })
}

#[test]
fn an_agent_that_waits_is_looked_for_until_it_goes_on() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        let session = scene.session("ses_1").await?;
        scene.agent.is_found(Err(NoService::NotInFront));
        scene.records(session, "ask").await?;
        assert_eq!(scene.agent.started().len(), 0);
        scene.agent.is_found(Ok(1));
        seconds(3).await;
        let far = scene.far()?;
        far.news.send(News::Cut(live(Vec::new()))).await?;
        asks(&far, &[("a", "May it?")]).await?;
        let one = scene.person(session)?;
        assert_eq!(one.asks().len(), 1);
        // The line breaks, and what it asked can't be answered meanwhile.
        scene.agent.is_found(Err(NoService::NotInFront));
        drop(far);
        a_moment().await;
        assert_eq!(one.asks(), []);
        scene.records(session, "stop").await?;
        seconds(3).await;
        let looked = scene.agent.looked();
        seconds(60).await;
        assert_eq!(scene.agent.looked(), looked);
        Ok(())
    })
}

/// The pane and the session in it wait once, in every list.
#[test]
fn a_question_is_counted_once_with_its_pane() -> Tested {
    played(async {
        let scene = Scene::new().await?;
        let (mut one, far) = looks(&scene).await?;
        let counts = || -> Tested<_> {
            let now = scene.place.host.with(|server, _| {
                let me = server.clients.get(&one.guest.id).ok_or("it left")?;
                let view = server.moment().host("here", &me.viewer());
                let view = view.map_err(|why| format!("{why:?}"))?;
                let known = &server.known;
                let live = (server.live.call(known), server.live.counted_working(known));
                Tested::Ok((view, live))
            });
            let (view, live) = now?;
            let lines = view.sessions.iter();
            let waits: u32 = lines.map(|line| line.needs_you).sum();
            Ok((waits, live))
        };
        assert_eq!(counts()?, (0, (0, 0)));
        asks(&far, &[("a", "May it?"), ("b", "Which?")]).await?;
        assert_eq!(counts()?, (1, (1, 0)));
        // The pane says it too.
        scene.place.host.with(|server, now| {
            let status = phux_protocol::v2::Status {
                activity: phux_protocol::v2::Activity::NeedsYou.into(),
                ..phux_protocol::v2::Status::default()
            };
            let known = &server.known;
            drop(server.live.status(known, scene.pane, status.into(), now));
        });
        assert_eq!(counts()?, (1, (1, 0)));
        one.sees()?;
        Ok(())
    })
}
