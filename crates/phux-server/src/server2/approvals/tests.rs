//! A guest asks, and the owner decides.

use std::time::Duration;

use phux_client_core::blocks::{OpenTab, Request};
use phux_core::FreshKeys as _;
use phux_core::block::{CloseTarget, PlaceAt, Why};
use phux_protocol::approvals::Approval;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client as ask;
use phux_protocol::v2::host::{APPROVALS, APPROVE, JSON};
use phux_protocol::v2::server::{Failed, ToClient};
use tokio::task::LocalSet;

use super::super::rights::tests::guest::{
    CLEAR, DISPLAY, Guest, LINE, Place, Tested, is_answer, opening, reason, send, why,
};
use super::*;
use crate::policy::ConnectionGrant;
use crate::state::OsKeys;

const WATCHES: &str = "observe,input,?signal,?terminate@global";

fn args(ask: &impl serde::Serialize) -> Tested<wire::Opaque> {
    Ok(wire::Opaque::new(JSON, serde_json::to_vec(ask)?))
}

fn reads(seen: Option<u64>, request_id: u32) -> Tested<FromClient> {
    let read = ask::BlockRead {
        request_id,
        caller: None,
        to: Box::new(Target::Host),
        method: APPROVALS.to_owned(),
        args: args(&ApprovalsAsked { seen })?,
        asked_by: None,
    };
    Ok(read.into())
}

pub(super) fn call(to: Target, method: &str, args: wire::Opaque) -> FromClient {
    let call = ask::BlockCall {
        request_id: 77,
        caller: None,
        to: Box::new(to),
        method: method.to_owned(),
        args,
        operation: wire::OperationId::from_bytes(OsKeys.fresh()),
        confirm: None,
        within_ms: None,
        asked_by: None,
    };
    call.into()
}

fn listed(answer: &[u8]) -> Tested<Vec<Approval>> {
    let answer: ApprovalsAnswer = serde_json::from_slice(answer)?;
    Ok(answer.approvals)
}

/// The owner says yes to what can't be done any more, and hears that.
async fn finds_it_changed(owner: &mut Guest, one: &Approval, why: &str) -> Tested {
    let Err(no) = decides(owner, one, true).await? else {
        return Err("it was done".into());
    };
    assert!(no.message.contains("approved, but not done"), "{no:?}");
    assert!(no.message.contains(why), "{no:?}");
    Ok(())
}

/// What waits, as the owner reads it.
pub(in crate::server2) async fn waits(owner: &mut Guest) -> Tested<Vec<Approval>> {
    let read = reads(None, 9)?;
    match owner.ask(|_| read).await? {
        Ok(ToClient::BlockResult(done)) => listed(&done.result.bytes),
        other => Err(format!("no list: {other:?}").into()),
    }
}

pub(in crate::server2) async fn decides(
    by: &mut Guest,
    one: &Approval,
    approve: bool,
) -> Tested<Result<(), Failed>> {
    let id = one.id.clone();
    let call = call(Target::Host, APPROVE, args(&ApproveAsked { id, approve })?);
    Ok(by.ask(|_| call).await?.map(|_| ()))
}

/// How what a guest asked came out, so far.
fn answers(guest: &mut Guest) -> Tested<Vec<String>> {
    let heard = guest.heard()?.into_iter().filter_map(|one| match one {
        ToClient::Failed(no) => Some(why(&no)),
        ToClient::HelloOk(_) | ToClient::EventSent(_) => None,
        _ => Some("done".to_owned()),
    });
    Ok(heard.collect())
}

fn blocks(place: &Place) -> usize {
    place.host.with(|server, _| server.known.blocks().count())
}

async fn run(test: impl Future<Output = Tested>) -> Tested {
    LocalSet::new().run_until(test).await
}

#[tokio::test]
async fn a_yes_does_it_once() -> Tested {
    let test = async {
        let place = Place::new().await?;
        let block = place.block(LINE, place.ours).await?;
        place.block(LINE, place.theirs).await?;
        let mut owner = place.join(&ConnectionGrant::owner());
        owner.tell(reads(Some(0), 5)?);

        let mut guest = place.guest(&[WATCHES])?;
        guest.tell_apply(&Request::close(CloseTarget::Block(block), 0))?;
        // Who had seen an empty list hears of it.
        let list = match owner.until(is_answer).await?.pop() {
            Some(ToClient::BlockResult(done)) => listed(&done.result.bytes)?,
            other => return Err(format!("no list: {other:?}").into()),
        };
        assert!(answers(&mut guest)?.is_empty(), "it waits");
        assert_eq!(blocks(&place), 2);
        let [one] = &list[..] else {
            return Err(format!("not one: {list:?}").into());
        };
        assert_eq!(one.method, "APPLY");
        assert_eq!(one.subjects, [format!("resource:{block}")]);
        assert_eq!(
            one.says.as_deref(),
            Some("Close @1 in session 'ours'"),
            "{one:?}"
        );
        assert_eq!(decides(&mut owner, one, true).await?.err(), None);
        assert_eq!(answers(&mut guest)?, ["done"]);
        assert_eq!(blocks(&place), 1);

        let again = decides(&mut owner, one, true).await?;
        assert_eq!(reason(again), "refused");
        assert!(waits(&mut owner).await?.is_empty());
        Ok(())
    };
    run(test).await
}

#[tokio::test]
async fn a_no_and_no_answer_do_nothing() -> Tested {
    let test = async {
        let place = Place::new().await?;
        let block = place.block(LINE, place.ours).await?;
        let mut owner = place.join(&ConnectionGrant::owner());
        let mut guest = place.guest(&[WATCHES])?;
        let close = Request::close(CloseTarget::Block(block), 0);
        guest.tell_apply(&close)?;
        let one = waits(&mut owner).await?.remove(0);
        decides(&mut owner, &one, false)
            .await?
            .map_err(|no| no.message)?;
        assert_eq!(answers(&mut guest)?, ["denied"]);

        guest.tell_apply(&close)?;
        // Its time begins once it is waited for.
        tokio::task::yield_now().await;
        tokio::time::pause();
        let ttl = ApprovalLimits::default().ttl;
        tokio::time::advance(ttl.saturating_sub(Duration::from_secs(1))).await;
        assert!(answers(&mut guest)?.is_empty());
        tokio::time::advance(Duration::from_secs(1)).await;
        match guest.until(is_answer).await?.pop() {
            Some(ToClient::Failed(no)) => assert_eq!(why(&no), "expired"),
            other => return Err(format!("it was done: {other:?}").into()),
        }
        assert!(waits(&mut owner).await?.is_empty());
        assert_eq!(blocks(&place), 1);
        Ok(())
    };
    run(test).await
}

/// The owner agreed to what they were shown.
#[tokio::test]
async fn more_than_was_shown_is_not_done() -> Tested {
    let test = async {
        let place = Place::new().await?;
        place.block(LINE, place.ours).await?;
        let mut owner = place.join(&ConnectionGrant::owner());
        let mut guest = place.guest(&[WATCHES])?;
        guest.tell_apply(&Request::close(CloseTarget::Session(place.ours), 0))?;
        let one = waits(&mut owner).await?.remove(0);
        let says = "Close session 'ours' with @1 in session 'ours'";
        assert_eq!(one.says.as_deref(), Some(says));
        let opens = OpenTab::of(opening(LINE)?);
        let opens = Request::open_tab(place.ours, None, &opens);
        owner.apply(&opens).await?.map_err(|no| no.message)?;
        finds_it_changed(&mut owner, &one, "no longer what").await?;
        assert_eq!(answers(&mut guest)?, ["changed"]);
        assert_eq!(blocks(&place), 2);
        Ok(())
    };
    run(test).await
}

/// A block that lives and dies with `parent`.
async fn binds(owner: &mut Guest, place: &Place, parent: BlockKey) -> Tested {
    let mut bound = opening(LINE)?;
    bound.block.bound_to = Some(parent);
    let opens = Request::open_tab(place.ours, None, &OpenTab::of(bound));
    owner.apply(&opens).await?.map_err(|no| no.message)?;
    Ok(())
}

/// What is bound to a block goes with it, also when the close can be undone.
#[tokio::test]
async fn a_close_shows_what_is_bound_to_it() -> Tested {
    let test = async {
        let place = Place::new().await?;
        let block = place.block(LINE, place.ours).await?;
        let mut owner = place.join(&ConnectionGrant::owner());
        binds(&mut owner, &place, block).await?;
        let mut guest = place.guest(&[WATCHES])?;
        for undo_for_ms in [0, 60_000] {
            guest.tell_apply(&Request::close(CloseTarget::Block(block), undo_for_ms))?;
        }
        let list = waits(&mut owner).await?;
        assert_eq!(list.len(), 2);
        for one in &list {
            assert_eq!(one.subjects.len(), 2, "{one:?}");
            let says = "Close @1 in session 'ours' with @2 in session 'ours'";
            assert_eq!(one.says.as_deref(), Some(says));
        }

        binds(&mut owner, &place, block).await?;
        for one in &list {
            finds_it_changed(&mut owner, one, "no longer what").await?;
        }
        assert_eq!(answers(&mut guest)?, ["changed", "changed"]);
        assert_eq!(blocks(&place), 3);
        Ok(())
    };
    run(test).await
}

/// The next server knows nothing of what waits, so nobody goes on waiting.
#[tokio::test]
async fn an_upgrade_refuses_what_waits() -> Tested {
    let test = async {
        let place = Place::new().await?;
        let block = place.block(LINE, place.ours).await?;
        let mut owner = place.join(&ConnectionGrant::owner());
        let mut guest = place.guest(&[WATCHES])?;
        guest.tell_apply(&Request::close(CloseTarget::Block(block), 0))?;
        let one = waits(&mut owner).await?.remove(0);
        let seen = place.host.with(|server, _| server.approvals.times);
        owner.tell(reads(Some(seen), 5)?);
        place.host.with(|server, _| server.refuse_held());
        assert_eq!(answers(&mut guest)?, ["withdrawn"]);
        let list = match owner.until(is_answer).await?.pop() {
            Some(ToClient::BlockResult(done)) => listed(&done.result.bytes)?,
            other => return Err(format!("no list: {other:?}").into()),
        };
        assert_eq!(list, []);
        assert_eq!(reason(decides(&mut owner, &one, true).await?), "refused");
        assert_eq!(blocks(&place), 1);
        Ok(())
    };
    run(test).await
}

/// Who may undo with an approval does not hear that there is nothing to undo.
#[tokio::test]
async fn an_undo_says_what_comes_back() -> Tested {
    let test = async {
        let place = Place::new().await?;
        let block = place.block(LINE, place.ours).await?;
        let mut owner = place.join(&ConnectionGrant::owner());
        let mut guest = place.guest(&[WATCHES])?;
        let undo = Request::undo_close(None);
        assert_eq!(reason(guest.apply(&undo).await?), "nothing_to_undo");
        let close = Request::close(CloseTarget::Block(block), 60_000);
        owner.apply(&close).await?.map_err(|no| no.message)?;
        guest.tell_apply(&undo)?;
        let one = waits(&mut owner).await?.remove(0);
        let says = "Undo the close of @1 in session 'ours'";
        assert_eq!(one.says.as_deref(), Some(says));
        let done = decides(&mut owner, &one, true).await?;
        done.map_err(|no| no.message)?;
        assert_eq!(answers(&mut guest)?, ["done"]);
        let closes = place.host.with(|server, _| server.known.closes().count());
        assert_eq!(closes, 0);
        Ok(())
    };
    run(test).await
}

/// A yes gives the right to that step and not the block that it was for.
#[tokio::test]
async fn an_approved_request_is_judged_again() -> Tested {
    let test = async {
        let place = Place::new().await?;
        let block = place.block(LINE, place.ours).await?;
        let mut owner = place.join(&ConnectionGrant::owner());
        let scope = format!("observe,?terminate@session:{}", place.ours);
        let mut guest = place.guest(&[&scope])?;
        let close = Request::close(CloseTarget::Block(block), 0);
        guest.tell_apply(&close)?;
        let one = waits(&mut owner).await?.remove(0);
        let to = PlaceAt::Detached {
            session: place.theirs,
            why: Why::Hidden,
        };
        let moved = owner.apply(&Request::place(block, to)).await?;
        moved.map_err(|no| no.message)?;
        finds_it_changed(&mut owner, &one, "").await?;
        assert_eq!(answers(&mut guest)?, ["not_found"]);
        assert_eq!(blocks(&place), 1);

        // And it was for one step: the next one waits again.
        let block = place.block(LINE, place.ours).await?;
        for _ in 0..2 {
            guest.tell_apply(&Request::close(CloseTarget::Block(block), 60_000))?;
        }
        let list = waits(&mut owner).await?;
        assert_eq!(list.len(), 2);
        decides(&mut owner, &list[0], true)
            .await?
            .map_err(|no| no.message)?;
        assert_eq!(answers(&mut guest)?, ["done"]);
        assert_eq!(waits(&mut owner).await?.len(), 1);
        Ok(())
    };
    run(test).await
}

/// Whatever kind a block is: what its creator declares is what waits.
#[tokio::test]
async fn input_and_any_method_wait() -> Tested {
    let test = async {
        let place = Place::new().await?;
        let block = place.block(DISPLAY, place.ours).await?;
        let mut owner = place.join(&ConnectionGrant::owner());
        let mut guest = place.guest(&["observe,input,?signal@global", "observe,?input@display"])?;
        let stream = guest.view(block).await?.map_err(|no| no.message)?;
        let at = guest.here(block);
        guest.tell(send(at, 3));
        guest.tell(call(
            Target::Block(at),
            CLEAR,
            wire::Opaque::new("text/plain", &b"all\x1b[2J"[..]),
        ));
        let list = waits(&mut owner).await?;
        let says: Vec<_> = list.iter().filter_map(|one| one.says.as_deref()).collect();
        assert_eq!(
            says,
            [
                "Send input to @1 in session 'ours'",
                "Use 'clear' on @1 in session 'ours'"
            ]
        );
        let sent: Vec<_> = list.iter().filter_map(|one| one.sent.as_deref()).collect();
        assert_eq!(sent, ["sent", "all\\u{1b}[2J"]);
        assert!(guest.seen()?.is_empty());
        for one in &list {
            decides(&mut owner, one, true)
                .await?
                .map_err(|no| no.message)?;
        }
        // The block has no such method, which only its creator knows.
        let mut seen = guest.sees(2).await?;
        seen.sort();
        assert_eq!(seen, ["refused: refused", "sent"]);
        // What is about this moment never waits.
        guest.types(stream, "typed");
        assert_eq!(guest.sees(1).await?.len(), 1);
        assert!(waits(&mut owner).await?.is_empty());
        Ok(())
    };
    run(test).await
}

#[tokio::test]
async fn only_the_owner_decides() -> Tested {
    let test = async {
        let place = Place::new().await?;
        let block = place.block(LINE, place.ours).await?;
        let mut owner = place.join(&ConnectionGrant::owner());
        let mut guest = place.guest(&[WATCHES])?;
        guest.tell_apply(&Request::close(CloseTarget::Block(block), 0))?;
        let one = waits(&mut owner).await?.remove(0);
        // Not even a program that may do all of it itself.
        for mut other in [place.guest(&["*@global"])?, guest] {
            let read = reads(None, 9)?;
            assert_eq!(reason(other.ask(|_| read).await?), "not_allowed");
            let decided = decides(&mut other, &one, true).await?;
            assert_eq!(reason(decided), "not_allowed");
        }
        assert_eq!(waits(&mut owner).await?.len(), 1);
        assert_eq!(blocks(&place), 1);
        Ok(())
    };
    run(test).await
}

#[tokio::test]
async fn little_waits_and_goes_with_its_client() -> Tested {
    let test = async {
        let place = Place::new().await?;
        let block = place.block(DISPLAY, place.ours).await?;
        let mut owner = place.join(&ConnectionGrant::owner());
        let mut guest = place.guest(&[WATCHES, "observe,?input@display"])?;
        let same = call(
            Target::Block(guest.here(block)),
            CLEAR,
            wire::Opaque::new("text/plain", Vec::new()),
        );
        guest.tell(same.clone());
        guest.tell(same);
        assert_eq!(answers(&mut guest)?, ["waits"]);
        let answer = ask::AskAnswer {
            request_id: 78,
            caller: None,
            block: guest.here(block),
            ask: "1".parse()?,
            revision: 1,
            operation: wire::OperationId::from_bytes(OsKeys.fresh()),
            reply: Box::new(wire::Private(wire::Open::Known(wire::Reply::Text(
                "a".repeat(MOST_BYTES),
            )))),
            asked_by: None,
        };
        guest.tell(FromClient::from(answer));
        assert_eq!(answers(&mut guest)?, ["too_many_wait"]);
        let most = ApprovalLimits::default().max_pending;
        for _ in 0..most {
            guest.tell_apply(&Request::close(CloseTarget::Block(block), 0))?;
        }
        assert_eq!(answers(&mut guest)?, ["too_many_wait"]);
        let list = waits(&mut owner).await?;
        assert_eq!(u32::try_from(list.len())?, most);
        // Nothing that can't be done is asked of the owner.
        let mut other = place.guest(&["observe,?terminate@global"])?;
        let gone = BlockKey::from_bytes(OsKeys.fresh());
        let close = Request::close(CloseTarget::Block(gone), 0);
        assert_eq!(reason(other.apply(&close).await?), "not_found");

        guest.leave();
        assert!(waits(&mut owner).await?.is_empty());
        let late = decides(&mut owner, &list[0], true).await?;
        assert_eq!(reason(late), "refused");
        assert_eq!(blocks(&place), 1);
        Ok(())
    };
    run(test).await
}
