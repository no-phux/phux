//! Every message a client can send, from a guest who names what it may not see.
//! One that is new does not compile here before it has its line.

use phux_protocol::v2::client::AskAnswer;
use phux_protocol::v2::{DataAt, Open, Private};

use super::guest::same;
use super::*;

/// What is named: a session, and a block in it.
#[derive(Clone, Copy)]
struct Named {
    session: wire::SessionKey,
    block: wire::BlockRef,
}

/// How it is refused, if it names a session or a block.
fn refused(message: &FromClient) -> Option<&'static str> {
    match message {
        FromClient::Apply(_)
        | FromClient::SessionRead(_)
        | FromClient::ViewOpen(_)
        | FromClient::SendInput(_)
        | FromClient::SizeClaim(_)
        | FromClient::LeaseClaim(_)
        | FromClient::BlockRead(_)
        | FromClient::BlockCall(_)
        | FromClient::AskAnswer(_)
        | FromClient::DataRead(_)
        | FromClient::DataWrite(_)
        | FromClient::Resolve(_) => Some("not_found"),
        // The one is of the host, which is not theirs, the other of the person,
        // who may do more than look here.
        FromClient::DetachClients(_) | FromClient::Seen(_) => Some("not_allowed"),
        // It hears of what it sees: here nothing.
        FromClient::Subscribe(_) => Some("done"),
        // Nobody can do the first yet. The next are about the connection, or what
        // it has already. What the last give is tested by itself: only what the
        // client sees.
        FromClient::Show(_)
        | FromClient::CallerAttach(_)
        | FromClient::CallerDetach(_)
        | FromClient::AgentRegister(_)
        | FromClient::Hello(_)
        | FromClient::To(_)
        | FromClient::Ping(_)
        | FromClient::Detach(_)
        | FromClient::ViewShown(_)
        | FromClient::ViewClose(_)
        | FromClient::Input(_)
        | FromClient::Resize(_)
        | FromClient::ViewUp(_)
        | FromClient::Showing(_)
        | FromClient::ReceiptRead(_)
        | FromClient::HostRead(_)
        | FromClient::FlavorsRead(_)
        | FromClient::CreatorsRead(_) => None,
    }
}

/// All that name something, as the first request of a client.
fn naming(it: Named) -> Tested<Vec<FromClient>> {
    let (request_id, caller) = (1, None);
    let operation = || wire::OperationId::from_bytes(OsKeys.fresh());
    let mut all: Vec<_> = NAMES_A_BLOCK
        .iter()
        .map(|message| message(it.block, request_id))
        .collect();
    let session = same(&it.session)?;
    let rename = Request::rename_session(session, "mine".to_owned());
    all.push(guest::change(&rename, request_id)?);
    all.push(
        ask::SessionRead {
            request_id,
            caller,
            session: it.session,
            host: None,
            name: None,
            asked_by: None,
        }
        .into(),
    );
    let calls = ask::BlockCall {
        request_id,
        caller,
        to: Box::new(ask::Target::Block(it.block)),
        method: guest::CLEAR.to_owned(),
        args: wire::Opaque::new("text/plain", Vec::new()),
        operation: operation(),
        confirm: Some(true),
        within_ms: None,
        asked_by: None,
    };
    all.push(calls.into());
    let yes = wire::Reply::Choice {
        chosen: ["0".to_owned()].into(),
        custom: None,
    };
    let answers = AskAnswer {
        request_id,
        caller,
        block: it.block,
        ask: "1".parse()?,
        revision: 1,
        operation: operation(),
        reply: Box::new(Private(Open::Known(yes))),
        asked_by: None,
    };
    all.push(answers.into());
    all.extend(about(it)?);
    Ok(all)
}

/// Those that ask for something kept, and those that no block hears of.
fn about(it: Named) -> Tested<Vec<FromClient>> {
    let (request_id, caller) = (1, None);
    let mut all = Vec::new();
    for at in [DataAt::Session(it.session), DataAt::Block(it.block.block)] {
        let (at, key) = (Box::new(at), "acme.note".to_owned());
        let reads = ask::DataRead {
            request_id,
            caller,
            at: at.clone(),
            key: key.clone(),
            prefix: None,
            asked_by: None,
        };
        let writes = ask::DataWrite {
            request_id,
            caller,
            at,
            key,
            value: Some(wire::Data("mine".into())),
            expected: None,
            asked_by: None,
        };
        all.extend([reads.into(), writes.into()]);
    }
    let leave = ask::DetachClients {
        request_id,
        caller,
        session: Some(it.session),
        asked_by: None,
    };
    all.push(leave.into());
    let words = same::<BlockKey>(&it.block.block)?;
    let means = ask::Resolve {
        request_id,
        caller,
        words: format!("^{words}"),
        of: None,
        asked_by: None,
    };
    all.push(means.into());
    let hears = wire::Subscription {
        sessions: vec![wire::SessionOn {
            host: it.block.host,
            session: it.session,
        }],
        ..wire::Subscription::default()
    };
    let hears = ask::Subscribe {
        request_id,
        caller,
        to: Box::new(hears),
        asked_by: None,
    };
    all.push(hears.into());
    let looked = wire::Looked {
        blocks: vec![wire::LookedAt {
            block: it.block,
            up_to: same(&crate::state::now_stamp())?,
        }],
    };
    let seen = ask::Seen {
        request_id,
        caller,
        looked: Box::new(looked),
        asked_by: None,
    };
    all.push(seen.into());
    Ok(all)
}

/// What is hidden is answered in every way like what never was.
#[tokio::test(start_paused = true)]
async fn every_message_is_judged() -> Tested {
    let judged = async {
        let place = Place::new().await?;
        let hidden = place.block(LINE, place.theirs).await?;
        let grant = format!("*@session:{}", place.ours);
        let named = |guest: &guest::Guest, session: SessionKey, block| {
            Tested::Ok(Named {
                session: same(&session)?,
                block: guest.here(block),
            })
        };
        let guest = place.guest(&[&grant])?;
        let hidden = named(&guest, place.theirs, hidden)?;
        let session = SessionKey::from_bytes(OsKeys.fresh());
        let never = named(&guest, session, BlockKey::from_bytes(OsKeys.fresh()))?;
        let plain = |said: String, it: Named| -> Tested<String> {
            let block: BlockKey = same(&it.block.block)?;
            let session: SessionKey = same(&it.session)?;
            let said = said.replace(&block.to_string(), "it");
            Ok(said.replace(&session.to_string(), "it"))
        };
        for (theirs, none) in naming(hidden)?.into_iter().zip(naming(never)?) {
            let name = theirs.spec().name;
            let expected = refused(&theirs).ok_or(name)?;
            let mut said = Vec::new();
            for (message, it) in [(theirs, hidden), (none, never)] {
                let mut guest = place.guest(&[&grant])?;
                let answer = guest.ask(|_| message).await?;
                let whole = match &answer {
                    Ok(done) => format!("{done:?}"),
                    Err(no) => format!("{:?} {} {:?}", no.code, no.message, no.refusal),
                };
                assert_eq!(reason(answer), expected, "{name}: {whole}");
                said.push(plain(whole, it)?);
                guest.leave();
            }
            assert_eq!(said[0], said[1], "{name}");
        }
        Ok(())
    };
    LocalSet::new().run_until(judged).await
}

/// What it takes to do that with a block that is seen, and with its session.
fn takes(message: &FromClient) -> &'static [Verb] {
    match message {
        FromClient::ViewOpen(_)
        | FromClient::BlockRead(_)
        | FromClient::DataRead(_)
        | FromClient::Resolve(_) => &[Verb::Observe],
        FromClient::SendInput(_) | FromClient::LeaseClaim(_) | FromClient::AskAnswer(_) => {
            &[Verb::Observe, Verb::Input]
        }
        FromClient::BlockCall(_) => &[Verb::Observe, Verb::Input, Verb::Signal],
        FromClient::SizeClaim(_) => &[Verb::Observe, Verb::Bind],
        FromClient::Apply(_) => &[Verb::Organize],
        // Who organizes a session need not see what is in it.
        FromClient::DataWrite(writes) if matches!(*writes.at, DataAt::Session(_)) => {
            &[Verb::Organize]
        }
        FromClient::DataWrite(_) => &[Verb::Observe, Verb::Organize],
        _ => &[],
    }
}

/// No right stands in for another.
#[tokio::test(start_paused = true)]
async fn every_message_takes_its_right_and_no_more() -> Tested {
    let judged = async {
        let place = Place::new().await?;
        let block = place.block(LINE, place.ours).await?;
        let owner = place.join(&ConnectionGrant::owner());
        let it = Named {
            session: same(&place.ours)?,
            block: owner.here(block),
        };
        let mut wrong = Vec::new();
        for lacks in Verb::ALL {
            for message in naming(it)? {
                if refused(&message) == Some("not_allowed") {
                    // It is of the host.
                    continue;
                }
                let mut guest = place.guest(&[&all_but(lacks, place.ours)])?;
                let (name, takes) = (message.spec().name, takes(&message));
                let why = reason(guest.ask(|_| message).await?);
                let is_refused = ["not_allowed", "not_found"].contains(&&*why);
                if is_refused != takes.contains(&lacks) {
                    wrong.push((name, lacks, why));
                }
                guest.leave();
            }
        }
        assert!(wrong.is_empty(), "{wrong:?}");
        Ok(())
    };
    LocalSet::new().run_until(judged).await
}

/// Neither what is answered nor what is told unasked.
#[tokio::test(start_paused = true)]
async fn nothing_that_is_said_names_what_is_hidden() -> Tested {
    let hides = async {
        let place = Place::new().await?;
        let (ours, theirs) = (place.ours, place.theirs);
        let hidden = place.block(LINE, theirs).await?;
        let grant = scoped_grant(&parse_scopes(&[&format!("*@session:{ours}")]), None)?;
        for (grant, sees) in [(ConnectionGrant::owner(), true), (grant, false)] {
            let mut one = place.join(&grant);
            let every = wire::Subscription {
                host: true,
                every_session: true,
                ..wire::Subscription::default()
            };
            let (request_id, caller) = (1, None);
            let hears = ask::Subscribe {
                request_id,
                caller,
                to: Box::new(every),
                asked_by: None,
            };
            let host = ask::HostRead {
                request_id,
                caller,
                asked_by: None,
            };
            let mut said = Vec::new();
            for message in [hears.into(), host.into()] {
                said.push(one.ask(|_| message).await?.map_err(|no| no.message)?);
            }
            let mut owner = place.join(&ConnectionGrant::owner());
            for change in [
                Request::rename_session(theirs, "theirs-now".to_owned()),
                Request::rename_block(hidden, Some("theirs-too".to_owned())),
                Request::rename_session(theirs, "theirs".to_owned()),
            ] {
                assert_eq!(reason(owner.apply(&change).await?), "done");
            }
            // What was told of that is there before this.
            assert_eq!(one.view(hidden).await?.is_ok(), sees);
            said.extend(one.heard()?);
            let said = format!("{said:?}");
            for name in [hidden.to_string(), theirs.to_string(), "theirs".to_owned()] {
                assert_eq!(said.contains(&name), sees, "{name}: {said}");
            }
        }
        Ok(())
    };
    LocalSet::new().run_until(hides).await
}
