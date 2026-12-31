//! What waits for the program that makes it.

use phux_client_core::blocks::{OpenTab, Request};
use phux_core::block::{BlockKey, CreatorGeneration, OnEnd, RunState};
use phux_protocol::v2::server::{Failed, ToClient};
use phux_resource::creator::{Creator as _, FromCreator, ToCreator};
use tokio::task::LocalSet;

use super::super::again;
use super::super::approvals::tests::{decides, waits};
use super::super::rights::tests::guest::{Guest, Place, Tested, is_answer, opening, reason};
use super::*;
use crate::creators::{ConnId, Line, Outgoing};
use crate::policy::ConnectionGrant;

const LATE: &str = "toy.late";

/// It is started by the server, and takes its time.
fn is_started_here(place: &Place) -> Tested {
    let late: CreatorName = LATE.parse()?;
    place.host.with(|server, _| {
        server
            .makers
            .offer(vec![Maker::new(late.clone(), Vec::new())]);
        server.makers.started.insert(late, 0);
    });
    Ok(())
}

fn runs(place: &Place, block: BlockKey) -> bool {
    place.host.with(|server, _| {
        let run = server.known.block(block).and_then(|row| row.run.as_ref());
        run.is_some_and(|run| run.state == RunState::Running)
    })
}

/// What it asked is held, and nothing else came to it.
pub(in crate::server) async fn is_held(
    owner: &mut Guest,
) -> Tested<phux_protocol::approvals::Approval> {
    loop {
        if let Some(one) = waits(owner).await?.pop() {
            return Ok(one);
        }
        tokio::task::yield_now().await;
    }
}

async fn answer(guest: &mut Guest) -> Tested<Result<ToClient, Failed>> {
    Ok(match guest.until(is_answer).await?.pop() {
        Some(ToClient::Failed(no)) => Err(no),
        Some(answer) => Ok(answer),
        None => return Err("no answer".into()),
    })
}

/// Before the owner is asked, and once more after they said yes.
#[tokio::test(start_paused = true)]
async fn what_an_approval_is_for_waits_for_its_maker() -> Tested {
    let test = async {
        let place = Place::new().await?;
        is_started_here(&place)?;
        let mut owner = place.join(&ConnectionGrant::owner());
        let mut guest = place.guest(&["observe,create,bind,organize,?signal@global"])?;
        guest.tell_apply(&Request::open_tab(
            place.ours,
            None,
            &OpenTab::of(opening(LATE)?),
        ))?;
        assert!(waits(&mut owner).await?.is_empty(), "nobody can make it");
        let had = place.link_line(LATE).await?;
        let asked = is_held(&mut owner).await?;

        place
            .host
            .with(|server, _| server.registry.disconnected(had));
        let comes = async {
            tokio::task::yield_now().await;
            place.link_line(LATE).await
        };
        let (decided, came) = tokio::join!(decides(&mut owner, &asked, true), comes);
        came?;
        assert_eq!(reason(decided?), "done");
        assert_eq!(reason(answer(&mut guest).await?), "done");
        Ok(())
    };
    LocalSet::new().run_until(test).await
}

/// Nobody here can start it, and whoever does may do so an hour later.
#[tokio::test(start_paused = true)]
async fn what_ended_with_a_server_comes_back_with_its_program() -> Tested {
    let test = async {
        let place = Place::new().await?;
        let had = place.link_line(LATE).await?;
        let mut opening = opening(LATE)?;
        opening.block.on_end = OnEnd::Keep;
        let block = place.open(opening, place.ours).await?;
        let run = place.host.with(|server, _| {
            let row = server.known.block(block)?;
            Some(row.run.as_ref()?.id)
        });
        let stops = Request::stop(block, run.ok_or("no run")?, true);
        let mut owner = place.join(&ConnectionGrant::owner());
        owner.apply(&stops).await?.map_err(|no| no.message)?;
        while !again::over(&place.host).contains_key(&LATE.parse()?) {
            tokio::task::yield_now().await;
        }
        place
            .host
            .with(|server, _| server.registry.disconnected(had));

        let all = [(block, run)];
        let starts = again::stopped(&place.host, again::over(&place.host), &all);
        let comes = async {
            tokio::time::advance(Duration::from_hours(1)).await;
            assert!(!runs(&place, block));
            place.link_line(LATE).await
        };
        let ((), came) = tokio::join!(starts, comes);
        came?;
        while !runs(&place, block) {
            tokio::task::yield_now().await;
        }
        Ok(())
    };
    LocalSet::new().run_until(test).await
}

/// One that a person started and that has not said yet what it has, with what
/// it hears.
async fn just_there(place: &Place) -> Tested<(ConnId, CreatorGeneration, Outgoing)> {
    let late: CreatorName = LATE.parse()?;
    let mut declared = phux_creator_kit::toy::Echo::default().declare();
    declared.name = late.clone();
    let (line, mut hears) = Line::new();
    let id = place.host.with(|server, _| {
        // What the server starts itself ends at once.
        let command = vec!["phux".into(), "--help".into()];
        server.makers.offer(vec![Maker::new(late.clone(), command)]);
        server.registry.connect(&late, Box::new(line))
    });
    let registers = FromCreator::CreatorRegister {
        declaration: serde_json::to_value(&declared)?,
        proof: None,
    };
    says(place, id, &registers)?;
    let ready = hears.next().await.ok_or("it was let go")?;
    match serde_json::from_str(&ready)? {
        ToCreator::CreatorReady(ready) => Ok((id, ready.generation, hears)),
        _ => Err(ready.into()),
    }
}

fn says(place: &Place, id: ConnId, said: &FromCreator) -> Tested {
    let line = serde_json::to_string(said)?;
    let hear = |server: &mut Server, now| server.registry.hear_line(id, &line, now);
    place.host.with(hear);
    Ok(())
}

/// It says in a moment what it has. A second one beside it would take what is
/// asked for.
#[tokio::test(start_paused = true)]
async fn one_that_a_person_started_is_waited_for() -> Tested {
    let test = async {
        let place = Place::new().await?;
        let (id, generation, _hears) = just_there(&place).await?;
        let lists = async {
            tokio::task::yield_now().await;
            let started = place.host.with(|server, _| server.makers.started.len());
            assert_eq!(started, 0, "another one was started");
            says(&place, id, &FromCreator::ListDone { generation })
        };
        let late = LATE.parse()?;
        let (came, listed) = tokio::join!(place.host.come(&late), lists);
        listed?;
        came?;
        Ok(())
    };
    LocalSet::new().run_until(test).await
}

/// Or never. Then the server starts one of its own.
#[tokio::test(start_paused = true)]
async fn one_that_hangs_is_in_nobodys_way() -> Tested {
    let test = async {
        let place = Place::new().await?;
        let (_, _, _hears) = just_there(&place).await?;
        let late = LATE.parse()?;
        let is_started = |server: &Server| server.makers.started.contains_key(&late);
        tokio::select! {
            biased;
            () = place.host.becomes(is_started) => Ok(()),
            came = place.host.come(&late) => Err(format!("none was started: {came:?}").into()),
        }
    };
    LocalSet::new().run_until(test).await
}

/// The first of several gets it, and the others what is left.
#[test]
fn what_two_open_the_first_one_gets() -> Tested {
    let opens = |schemes: &[&str], formats: &[&str]| {
        let all = |of: &[&str]| of.iter().map(|one| (*one).to_owned()).collect();
        Some(Opens {
            flavor: "x".parse().ok()?,
            schemes: all(schemes),
            formats: all(formats),
        })
    };
    let maker = |name: &str, opens: Option<Opens>| -> Tested<Maker> {
        let mut maker = Maker::new(name.parse()?, Vec::new());
        maker.opens.extend(opens);
        Ok(maker)
    };
    let all = [
        maker("a.first", opens(&["https"], &[]))?,
        maker("a.second", opens(&["http", "https"], &["text/html"]))?,
        maker("a.third", opens(&["http"], &["text/html"]))?,
        maker("a.first", opens(&["gemini"], &[]))?,
    ];
    let named = by_name(all.into_iter());
    let has = |name: &str| -> Tested<_> { Ok(named[&name.parse()?].opens.clone()) };
    assert_eq!(has("a.first")?, Vec::from_iter(opens(&["https"], &[])));
    assert_eq!(
        has("a.second")?,
        Vec::from_iter(opens(&["http"], &["text/html"]))
    );
    assert_eq!(has("a.third")?, []);
    Ok(())
}
