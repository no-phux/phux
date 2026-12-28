//! What a start of the server finds that ended with the one before.

use phux_core::block::{OnEnd, Opaque, RunId, RunState};
use phux_creator_kit::toy::Echo;
use phux_protocol::v2::client::SessionRead;
use tokio::time::Instant;

use super::guest::{WHOLE, same};
use super::*;
use crate::server2::again;

/// One of `creator` that greets like this, and has ended.
pub(in crate::server2) async fn ended(
    place: &Place,
    creator: &str,
    greeting: &str,
) -> Tested<BlockKey> {
    let mut opening = opening(creator)?;
    opening.options = Echo::options(greeting);
    opening.block.on_end = OnEnd::Keep;
    let block = place.open(opening, place.ours).await?;
    stop(place, block).await?;
    Ok(block)
}

pub(in crate::server2) async fn stop(place: &Place, block: BlockKey) -> Tested {
    let stops = Request::stop(block, run_of(place, block).ok_or("no run")?, true);
    let mut owner = place.join(&ConnectionGrant::owner());
    owner.apply(&stops).await?.map_err(|no| no.message)?;
    until(place, block, RunState::Ended).await;
    Ok(())
}

pub(in crate::server2) fn runs_again(place: &Place, block: BlockKey) -> Tested<Request> {
    runs_with(place, block, None)
}

pub(in crate::server2) fn runs_with(
    place: &Place,
    block: BlockKey,
    options: Option<Opaque>,
) -> Tested<Request> {
    let seen = place.host.with(|server, _| {
        let row = server.known.block(block);
        row.map(|row| row.revision)
    });
    Ok(Request::run_again(block, seen.ok_or("no block")?, options))
}

/// What a server does at its start, if `all` ended with the one before.
fn stopped<'a>(place: &'a Place, all: &'a [again::Ended]) -> impl Future<Output = ()> + 'a {
    again::stopped(&place.host, again::over(&place.host), all)
}

fn with_run(place: &Place, block: BlockKey) -> Tested<again::Ended> {
    Ok((block, Some(run_of(place, block).ok_or("no run")?)))
}

pub(in crate::server2) async fn until(place: &Place, block: BlockKey, state: RunState) {
    while state_of(place, block) != Some(state) {
        tokio::task::yield_now().await;
    }
}

fn state_of(place: &Place, block: BlockKey) -> Option<RunState> {
    let state = |server: &Server| Some(server.known.block(block)?.run.as_ref()?.state);
    place.host.with(|server, _| state(server))
}

pub(in crate::server2) fn run_of(place: &Place, block: BlockKey) -> Option<RunId> {
    let run = |server: &Server| Some(server.known.block(block)?.run.as_ref()?.id);
    place.host.with(|server, _| run(server))
}

#[tokio::test(start_paused = true)]
async fn a_session_is_read_whatever_its_blocks_would_run() -> Tested {
    let test = async {
        let place = Place::new().await?;
        let short = ended(&place, LINE, "vi").await?;
        let long = ended(&place, LINE, &"x".repeat(200 * 1024)).await?;
        let two_lines = ended(&place, LINE, "a\nb").await?;
        stopped(&place, &[]).await;

        let mut owner = place.join(&ConnectionGrant::owner());
        let session = same(&place.ours)?;
        let read = owner.ask(|request_id| {
            let read = SessionRead {
                request_id,
                caller: None,
                host: None,
                session,
                name: None,
                asked_by: None,
            };
            read.into()
        });
        let ToClient::SessionViewed(read) = read.await?.map_err(|no| no.message)? else {
            return Err("no session".into());
        };
        let view = read.view.read()?;
        assert!(!format!("{view:?}").contains(WHOLE));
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
            let never = ended(&place, LINE, "never").await?;
            all.push(with_run(&place, never)?);
        }
        let other = ended(&place, DISPLAY, "there").await?;
        all.push(with_run(&place, other)?);
        // Of the first creator.
        let pump = place.pumps.first().ok_or("no pump")?;
        pump.abort();

        let begins = Instant::now();
        let comes = async {
            until(&place, other, RunState::Running).await;
            begins.elapsed()
        };
        let (came, ()) = tokio::join!(comes, stopped(&place, &all));
        assert!(came.is_zero(), "{came:?}");
        let took = begins.elapsed().as_secs();
        assert_eq!(took, 5, "for all three of them");
        assert_eq!(state_of(&place, all[0].0), Some(RunState::Ended));
        Ok(())
    };
    LocalSet::new().run_until(test).await
}

/// Clients are in while the server asks. What a person ended stays ended.
#[tokio::test(start_paused = true)]
async fn what_a_person_ended_meanwhile_is_not_started_again() -> Tested {
    let test = async {
        let place = Place::new().await?;
        let blocks = [
            ended(&place, LINE, "first").await?,
            ended(&place, LINE, "second").await?,
        ];
        let all = [with_run(&place, blocks[0])?, with_run(&place, blocks[1])?];
        let mut start = std::pin::pin!(stopped(&place, &all));
        // It has asked for one of them, and the other one waits.
        tokio::select! {
            biased;
            () = &mut start => return Err("it did not ask".into()),
            () = std::future::ready(()) => {}
        }
        let mut owner = place.join(&ConnectionGrant::owner());
        for block in blocks {
            let again = runs_again(&place, block)?;
            owner.apply(&again).await?.map_err(|no| no.message)?;
            until(&place, block, RunState::Running).await;
            stop(&place, block).await?;
        }
        let runs = || blocks.map(|block| run_of(&place, block));
        let before = runs();
        start.await;
        assert_eq!(runs(), before);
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
        let again = runs_again(&place, block)?;
        let mut inside = place.join(&ConnectionGrant::owner());
        inside.sits_in(block);
        assert_eq!(reason(inside.apply(&again).await?), "needs_owner");
        let mut unplaced = place.join(&ConnectionGrant::owner());
        unplaced.is_unplaced();
        assert_eq!(reason(unplaced.apply(&again).await?), "needs_owner");
        let mut owner = place.join(&ConnectionGrant::owner());
        owner.apply(&again).await?.map_err(|no| no.message)?;
        until(&place, block, RunState::Running).await;
        Ok(())
    };
    LocalSet::new().run_until(test).await
}

/// Other options make it another block, so bringing them takes what opening
/// one in its session does. Without them, what is there runs.
#[tokio::test(start_paused = true)]
async fn options_of_ones_own_take_the_right_to_open() -> Tested {
    let test = async {
        let place = Place::new().await?;
        let block = ended(&place, LINE, "theirs").await?;
        let session = place.ours;
        let this = format!("create,observe@resource:{block}");
        for (more, says) in [
            (
                format!("observe,input,organize@session:{session}"),
                "not_allowed",
            ),
            (format!("create@session:{}", place.theirs), "not_allowed"),
            (format!("create@session:{session}"), "done"),
        ] {
            let mut guest = place.guest(&[&this, &more])?;
            let own = Some(Echo::options("mine"));
            let answer = guest.apply(&runs_with(&place, block, own)?).await?;
            assert_eq!(reason(answer), says, "{more}");
        }
        until(&place, block, RunState::Running).await;
        stop(&place, block).await?;
        let mut guest = place.guest(&[&this])?;
        let answer = guest.apply(&runs_again(&place, block)?).await?;
        assert_eq!(reason(answer), "done");
        until(&place, block, RunState::Running).await;
        Ok(())
    };
    LocalSet::new().run_until(test).await
}

/// A right on one block is one on its content, whatever class that has. It
/// is none on what other options would make of it.
#[tokio::test(start_paused = true)]
async fn options_of_ones_own_take_the_class_by_its_name() -> Tested {
    let test = async {
        let place = Place::new().await?;
        let block = ended(&place, DISPLAY, "theirs").await?;
        let this = format!("create,observe@resource:{block}");
        let here = format!("create,observe@session:{}", place.ours);
        let opens = Request::open_tab(place.ours, None, &OpenTab::of(opening(DISPLAY)?));
        for (more, says) in [("signal@global", "not_allowed"), ("create@display", "done")] {
            let mut guest = place.guest(&[&this, &here, more])?;
            let own = Some(Echo::options("mine"));
            let answer = guest.apply(&runs_with(&place, block, own)?).await?;
            assert_eq!(reason(answer), says, "{more}");
            let answer = guest.apply(&opens).await?;
            assert_eq!(reason(answer), says, "a new one, {more}");
        }
        until(&place, block, RunState::Running).await;
        stop(&place, block).await?;
        let mut guest = place.guest(&[&this])?;
        let answer = guest.apply(&runs_again(&place, block)?).await?;
        assert_eq!(reason(answer), "done");
        Ok(())
    };
    LocalSet::new().run_until(test).await
}

/// The owner's own device may agree and answer. Once it says that it only
/// looks, it does neither.
#[tokio::test(start_paused = true)]
async fn who_only_looks_says_yes_to_nothing() -> Tested {
    let test = async {
        let place = Place::new().await?;
        let device = parse_scopes(&[crate::workload::PAIRED_DEVICE_SCOPE]);
        let device = scoped_grant(&device, None)?.with_kind(PrincipalKind::Human);
        let block = ended(&place, LINE, "ask first").await?;
        let again = runs_again(&place, block)?;
        for (only_looks, says) in [(true, "not_allowed"), (false, "done")] {
            let mut one = place.join_as(&device, only_looks);
            let block = one.here(block);
            let answer = ask::AskAnswer {
                request_id: 1,
                caller: None,
                block,
                ask: same(&"go")?,
                revision: 1,
                operation: wire::OperationId::from_bytes([7; 16]),
                reply: Box::new(wire::Private(wire::Open::Known(wire::Reply::Text(
                    "yes".to_owned(),
                )))),
                asked_by: None,
            };
            let answered = one.ask(|_| answer.into()).await?;
            assert_eq!(reason(answered), says, "an answer");
            assert_eq!(reason(one.apply(&again).await?), says, "a run");
        }
        Ok(())
    };
    LocalSet::new().run_until(test).await
}
