//! Whose clipboard a guest reaches, and who can offer theirs.

use phux_protocol::v2::client as ask;
use phux_protocol::v2::host::JSON;
use phux_protocol::v2::host::clipboard::{COPY, Copied, NEXT, PASTE, Paste, REPLY, Reply, Wanted};
use serde::Serialize;

use super::guest::Guest;
use super::*;

fn reads(method: &str, args: &impl Serialize, request_id: u32) -> Tested<ask::FromClient> {
    let read = ask::BlockRead {
        request_id,
        caller: None,
        to: Box::new(ask::Target::Host),
        method: method.to_owned(),
        args: wire::Opaque::new(JSON, serde_json::to_vec(args)?),
        asked_by: None,
    };
    Ok(read.into())
}

fn calls(method: &str, args: &impl Serialize, request_id: u32) -> Tested<ask::FromClient> {
    let call = ask::BlockCall {
        request_id,
        caller: None,
        operation: wire::OperationId::from_bytes(OsKeys.fresh()),
        to: Box::new(ask::Target::Host),
        method: method.to_owned(),
        args: wire::Opaque::new(JSON, serde_json::to_vec(args)?),
        within_ms: None,
        confirm: None,
        asked_by: None,
    };
    Ok(call.into())
}

fn copies(block: wire::BlockRef, request_id: u32) -> Tested<ask::FromClient> {
    let text = "echo".to_owned();
    let block = block.block;
    calls(COPY, &Copied { block, text }, request_id)
}

/// It has the block in front, and offers its clipboard.
fn offers(one: &Guest, session: SessionKey, block: wire::BlockRef) -> Tested {
    one.tell(ask::Showing {
        session: Some(wire::SessionKey::from_bytes(*session.as_bytes())),
        tab: None,
        block: Some(block.block),
        zoomed: None,
        visible: None,
    });
    one.tell(reads(NEXT, &serde_json::json!({}), 900)?);
    Ok(())
}

/// Text on the clipboard is typed by the person, so it takes the right to type
/// to put it there, and as much to read it.
#[tokio::test(start_paused = true)]
async fn who_may_not_type_reaches_no_clipboard() -> Tested {
    let asked = async {
        let place = Place::new().await?;
        let block = place.block(LINE, place.ours).await?;
        let mut person = place.join(&ConnectionGrant::owner());
        let at = person.here(block);
        offers(&person, place.ours, at)?;
        let mut guest = place.guest(&[&all_but(Verb::Input, place.ours)])?;
        for message in [copies(at, 1)?, calls(PASTE, &Paste { block: at.block }, 1)?] {
            let no = guest.ask(|_| message).await?;
            let no = no.err().ok_or("it was done")?;
            assert!(no.message.contains("may not do that"), "{no:?}");
        }
        tokio::task::yield_now().await;
        assert_eq!(person.seen()?, [""; 0]);

        // Who may type there needs no right to anything else on this computer.
        let guest = place.guest(&[&format!("observe,input@session:{}", place.ours)])?;
        guest.tell(copies(at, 1)?);
        let asked = person.until(is_answer).await?;
        let Some(ToClient::BlockResult(asked)) = asked.last() else {
            return Err("no request".into());
        };
        let asked: Wanted = serde_json::from_slice(&asked.result.bytes)?;
        assert_eq!(asked.copy.as_deref(), Some("echo"));
        Ok(())
    };
    LocalSet::new().run_until(asked).await
}

/// An agent could offer one of its own, and be given what is copied.
#[tokio::test(start_paused = true)]
async fn a_program_in_a_block_is_nobodys_clipboard() -> Tested {
    let asked = async {
        let place = Place::new().await?;
        let block = place.block(LINE, place.ours).await?;
        for hides in [false, true] {
            let mut agent = place.join(&ConnectionGrant::owner());
            if hides {
                agent.is_unplaced();
            } else {
                agent.sits_in(block);
            }
            let at = agent.here(block);
            offers(&agent, place.ours, at)?;
            let mut other = place.join(&ConnectionGrant::owner());
            let message = copies(at, 1)?;
            let no = other.ask(|_| message).await?.err().ok_or("it was done")?;
            let why = if hides { "can't tell" } else { "nobody" };
            assert!(no.message.contains(why), "{no:?}");
            assert_eq!(agent.seen()?, [""; 0]);
        }
        Ok(())
    };
    LocalSet::new().run_until(asked).await
}

/// Whoever may be asked can also answer, and nobody else can for them.
#[tokio::test(start_paused = true)]
async fn a_guest_who_may_type_is_asked_and_answers() -> Tested {
    let asked = async {
        let place = Place::new().await?;
        let block = place.block(LINE, place.ours).await?;
        let types = format!("observe,input@session:{}", place.ours);
        let grant = scoped_grant(&parse_scopes(&[&types]), None)?;
        // A paired device is a person.
        let mut guest = place.join(&grant.with_kind(PrincipalKind::Human));
        let at = guest.here(block);
        offers(&guest, place.ours, at)?;
        // An upgrade does not wait for what may never come, but for an answer.
        let owes_nothing = || place.host.with(|server, _| server.owes_nothing());
        assert!(owes_nothing());
        let mut owner = place.join(&ConnectionGrant::owner());
        owner.tell(copies(at, 1)?);
        assert!(!owes_nothing());
        let given = guest.until(is_answer).await?;
        let Some(ToClient::BlockResult(given)) = given.last() else {
            return Err("no request".into());
        };
        let given: Wanted = serde_json::from_slice(&given.result.bytes)?;
        let done = Reply {
            id: given.id,
            ..Reply::default()
        };
        let mut other = place.guest(&[&types])?;
        let message = calls(REPLY, &done, 1)?;
        assert!(other.ask(|_| message).await?.is_err());
        let message = calls(REPLY, &done, 1)?;
        guest.ask(|_| message).await?.map_err(|no| no.message)?;
        let heard = owner.until(is_answer).await?;
        assert!(matches!(heard.last(), Some(ToClient::BlockResult(_))));
        Ok(())
    };
    LocalSet::new().run_until(asked).await
}
