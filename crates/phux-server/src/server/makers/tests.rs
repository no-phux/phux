//! What waits for the program that makes it.

use phux_client_core::blocks::{OpenTab, Request};
use phux_core::block::{BlockKey, OnEnd, RunState};
use phux_protocol::v2::server::{Failed, ToClient};
use phux_resource::creator::{Creator as _, FromCreator, ToCreator};
use tokio::task::LocalSet;

use super::super::again;
use super::super::approvals::tests::{decides, waits};
use super::super::rights::tests::guest::{Guest, Place, Tested, is_answer, opening, reason};
use super::*;
use crate::creators::Line;
use crate::policy::ConnectionGrant;

const LATE: &str = "toy.late";

/// It is started by the server, and takes its time.
fn is_started_here(place: &Place) -> Tested {
    let late: CreatorName = LATE.parse()?;
    place.host.with(|server, _| {
        server.makers.programs.insert(late.clone(), Vec::new());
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

/// It is there, and says in a moment what it has. A second one beside it would
/// take what is asked for.
#[tokio::test(start_paused = true)]
async fn one_that_a_person_started_is_waited_for() -> Tested {
    let test = async {
        let place = Place::new().await?;
        let late: CreatorName = LATE.parse()?;
        let says = |id, said: &FromCreator| {
            let line = serde_json::to_string(said)?;
            place
                .host
                .with(|server, now| server.registry.hear_line(id, &line, now));
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let mut declared = phux_creator_kit::toy::Echo::default().declare();
        declared.name = late.clone();
        let (line, mut hears) = Line::new();
        let id = place.host.with(|server, _| {
            // It would end at once.
            let args = vec!["--help".into()];
            server.makers.programs.insert(late.clone(), args);
            server.registry.connect(&late, Box::new(line))
        });
        let declaration = serde_json::to_value(&declared)?;
        says(
            id,
            &FromCreator::CreatorRegister {
                declaration,
                proof: None,
            },
        )?;
        let ready = hears.next().await.ok_or("it was let go")?;
        let ToCreator::CreatorReady(ready) = serde_json::from_str(&ready)? else {
            return Err(ready.into());
        };
        let lists = async {
            tokio::task::yield_now().await;
            let started = place.host.with(|server, _| server.makers.started.len());
            assert_eq!(started, 0, "another one was started");
            let generation = ready.generation;
            says(id, &FromCreator::ListDone { generation })
        };
        let (came, listed) = tokio::join!(place.host.come(&late), lists);
        listed?;
        came?;
        Ok(())
    };
    LocalSet::new().run_until(test).await
}
