//! What a start of the server finds that ended with the one before.

use phux_core::block::{OnEnd, RunState};
use phux_creator_kit::toy::Echo;
use phux_protocol::v2::client::SessionRead;
use tokio::time::Instant;

use super::guest::same;
use super::*;
use crate::server2::again::stopped;

/// One of `creator` that greets like this, and has ended.
async fn ended(place: &Place, creator: &str, greeting: &str) -> Tested<BlockKey> {
    let mut opening = opening(creator)?;
    opening.options = Echo::options(greeting);
    opening.block.on_end = OnEnd::Keep;
    let block = place.open(opening, place.ours).await?;
    let run = place.host.with(|server, _| {
        let run = server.known.block(block)?.run.as_ref()?.id;
        Some(run)
    });
    let stops = Request::stop(block, run.ok_or("no run")?, true);
    let mut owner = place.join(&ConnectionGrant::owner());
    owner.apply(&stops).await?.map_err(|no| no.message)?;
    until(place, block, RunState::Ended).await;
    Ok(block)
}

async fn until(place: &Place, block: BlockKey, state: RunState) {
    while state_of(place, block) != Some(state) {
        tokio::task::yield_now().await;
    }
}

fn state_of(place: &Place, block: BlockKey) -> Option<RunState> {
    let state = |server: &Server| Some(server.known.block(block)?.run.as_ref()?.state);
    place.host.with(|server, _| state(server))
}

#[tokio::test(start_paused = true)]
async fn a_session_is_read_whatever_its_blocks_would_run() -> Tested {
    let test = async {
        let place = Place::new().await?;
        let short = ended(&place, LINE, "vi").await?;
        let long = ended(&place, LINE, &"x".repeat(200 * 1024)).await?;
        let two_lines = ended(&place, LINE, "a\nb").await?;
        stopped(&place.host, &[]).await;

        let mut owner = place.join(&ConnectionGrant::owner());
        let session = same(&place.ours)?;
        let read = owner.ask(|request_id| {
            let read = SessionRead {
                request_id,
                caller: None,
                host: None,
                session,
                asked_by: None,
            };
            read.into()
        });
        let ToClient::SessionViewed(read) = read.await?.map_err(|no| no.message)? else {
            return Err("no session".into());
        };
        let view = read.view.read()?;
        let title = |block: BlockKey| -> Tested<_> {
            let block: wire::BlockKey = same(&block)?;
            let mut blocks = view.blocks.iter();
            let view = blocks.find(|view| view.block.key == block);
            let status = view.ok_or("no block")?.status.as_ref();
            Ok(status.and_then(|status| status.title.clone()))
        };
        assert_eq!(title(short)?.as_deref(), Some("vi"));
        assert_eq!((title(long)?, title(two_lines)?), (None, None));
        Ok(())
    };
    LocalSet::new().run_until(test).await
}

/// One creator that says nothing holds nobody else back, and is not asked for
/// each of its blocks.
#[tokio::test(start_paused = true)]
async fn a_start_waits_once_for_a_creator_that_says_nothing() -> Tested {
    let test = async {
        let place = Place::new().await?;
        let mut all = Vec::new();
        for _ in 0..3 {
            all.push(ended(&place, LINE, "never").await?);
        }
        let other = ended(&place, DISPLAY, "there").await?;
        all.push(other);
        // Of the first creator.
        let pump = place.pumps.first().ok_or("no pump")?;
        pump.abort();

        let begins = Instant::now();
        let comes = async {
            until(&place, other, RunState::Running).await;
            begins.elapsed()
        };
        let (came, ()) = tokio::join!(comes, stopped(&place.host, &all));
        assert!(came.is_zero(), "{came:?}");
        let took = begins.elapsed().as_secs();
        assert_eq!(took, 5, "for all three of them");
        assert_eq!(state_of(&place, all[0]), Some(RunState::Ended));
        Ok(())
    };
    LocalSet::new().run_until(test).await
}

/// It has the same socket as its owner, and may be an agent.
#[tokio::test(start_paused = true)]
async fn a_program_in_a_block_gives_nobody_their_yes() -> Tested {
    let test = async {
        let place = Place::new().await?;
        let block = ended(&place, LINE, "ask first").await?;
        let seen = place.host.with(|server, _| {
            let row = server.known.block(block);
            row.map(|row| row.revision)
        });
        let again = Request::run_again(block, seen.ok_or("no block")?, None);
        let mut inside = place.join(&ConnectionGrant::owner());
        inside.sits_in(block);
        assert_eq!(reason(inside.apply(&again).await?), "needs_owner");
        let mut owner = place.join(&ConnectionGrant::owner());
        owner.apply(&again).await?.map_err(|no| no.message)?;
        until(&place, block, RunState::Running).await;
        Ok(())
    };
    LocalSet::new().run_until(test).await
}
