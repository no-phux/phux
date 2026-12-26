//! Real requests from someone who sees half of what is there.
//!
//! Each that names something hidden is sent twice, once as it is and once
//! with keys nobody ever had in place of the hidden ones. The answers must
//! be the same, and nothing may have happened.

use std::collections::BTreeMap;

use phux_core::block::{Block, CloseTarget, Op, Reach};
use phux_core::{OperationId, SessionKey};
use phux_protocol::v2 as wire;
use phux_protocol::v2::server::Failure;
use phux_server::edge2::Viewer;

use crate::host::{Host, is_shared, numbered, session};
use crate::play::{Rng, any_op, env};

/// What is hidden from the guest, by its key as text: with a key nobody
/// ever had, and any name it has.
fn hidden(host: &Host, sees: &dyn Fn(SessionKey) -> bool) -> BTreeMap<String, Option<String>> {
    let shows = |block: &Block| sees(block.session) && is_shared(block);
    let blocks = host.model.blocks().filter(|block| !shows(block));
    let blocks = blocks.map(|block| (block.key.to_string(), block.name.clone()));
    let sessions = host.model.sessions().filter(|session| !sees(session.key));
    let sessions = sessions.map(|session| (session.key.to_string(), None));
    let tab_shows = |tab: &phux_core::block::Tab| {
        let mut blocks = tab.blocks().filter_map(|key| host.model.block(key));
        blocks.any(&shows)
    };
    let tabs = host.model.tabs().filter(|tab| !tab_shows(tab));
    let tabs = tabs.map(|tab| (tab.key.to_string(), None));
    let mut all: BTreeMap<_, _> = blocks.chain(sessions).chain(tabs).collect();
    for close in host.model.closes() {
        let known = match close.target {
            CloseTarget::Session(key) => sees(key),
            CloseTarget::Tab(key) => !all.contains_key(&key.to_string()),
            CloseTarget::Block(key) => !all.contains_key(&key.to_string()),
        };
        if !known {
            all.insert(close.close.to_string(), None);
        }
    }
    all
}

/// The same request about things that were never there, and what became what.
fn about_nothing(
    op: &wire::Op,
    hidden: &BTreeMap<String, Option<String>>,
) -> Option<(wire::Op, Vec<(String, String)>)> {
    let mut text = serde_json::to_string(op).unwrap();
    let mut swapped = Vec::new();
    for (n, key) in hidden.keys().enumerate() {
        if text.contains(key.as_str()) {
            let mut bytes = numbered(u32::try_from(n).unwrap() + 1);
            bytes[0] = 0xEE;
            let nothing = SessionKey::from_bytes(bytes).to_string();
            text = text.replace(key.as_str(), &nothing);
            swapped.push((key.clone(), nothing));
        }
    }
    (!swapped.is_empty()).then(|| (serde_json::from_str(&text).unwrap(), swapped))
}

/// A request that also undoes, which nothing else here asks for.
fn some_op(rng: &mut Rng, host: &Host, asked: &[OperationId]) -> Option<Op> {
    let closes: Vec<_> = host.model.closes().map(|close| close.close).collect();
    match rng.below(12) {
        0 => Some(Op::UndoClose {
            close: Some(rng.pick(&closes)?),
        }),
        1 => Some(Op::Undo {
            original: rng.pick(asked)?,
        }),
        _ => any_op(rng, host),
    }
}

#[test]
fn what_a_sender_can_not_see_does_not_exist_for_it() {
    let seed = env("PHUX_TEST_EDGE2_SEED", 1);
    let odd = |key: SessionKey| !key.as_bytes()[15].is_multiple_of(3);
    let guest = Viewer::only(&odd, &is_shared);
    let (mut same, mut done, mut refused) = (0_u64, 0_u64, 0_u64);
    let histories = env("PHUX_TEST_EDGE2_HISTORIES", 25);
    for history in 0..histories {
        let mut rng = Rng((seed << 20) + history + 1);
        let mut host = Host::new();
        let mut asked = Vec::new();
        for step in 0..80 {
            host.now += 10;
            let Some(op) = some_op(&mut rng, &host, &asked) else {
                continue;
            };
            if rng.one_in(2) {
                asked.extend(host.ask(op).ok().map(|done| done.operation));
                continue;
            }
            // Those only the server makes have no form on the wire.
            let Ok(op) = serde_json::from_value(serde_json::to_value(&op).unwrap()) else {
                continue;
            };
            let secret = hidden(&host, &odd);
            let said = format!("history {history}, step {step}: {op:?}");
            let operation = host.operation();
            let before = host.model.clone();
            let answer = host.send(operation, &op, &guest, &|_, _| true);
            if let Some((nothing, swapped)) = about_nothing(&op, &secret) {
                let told = answer.expect_err(&said);
                assert_eq!(told.outcome, Failure::Refused, "{said}");
                assert!(host.model == before, "{said}");
                let operation = host.operation();
                let none = host.send(operation, &nothing, &guest, &|_, _| true);
                let mut told = format!("{told:?}");
                for (key, nothing) in swapped {
                    told = told.replace(&key, &nothing);
                }
                assert_eq!(told, format!("{:?}", none.expect_err(&said)), "{said}");
                same += 1;
                continue;
            }
            // It named nothing hidden, and must hear of nothing hidden.
            match &answer {
                Ok(_) => done += 1,
                Err(_) => refused += 1,
            }
            asked.extend(answer.is_ok().then_some(operation));
            let told = format!("{answer:?}");
            for (key, name) in &secret {
                assert!(!told.contains(key.as_str()), "{said}\n{told}");
                let name = name.as_ref().filter(|name| told.contains(name.as_str()));
                assert_eq!(name, None, "{said}\n{told}");
            }
        }
    }
    assert!(
        same > 200 && done > 100 && refused > 30,
        "{same} {done} {refused}"
    );
}

/// What was asked before is answered again, though what it was about is
/// hidden by now.
#[test]
fn a_retry_is_not_told_that_what_it_changed_does_not_exist() {
    let mut host = Host::new();
    let (_, blocks) = session(&mut host, "mine", &[Reach::Granted]);
    let guest = Viewer::only(&|_| true, &is_shared);
    let block = blocks[0];
    let name = Some("x".to_owned());
    let op = Op::BlockRename {
        block,
        name,
        apart: false,
    };
    let op = serde_json::from_value(serde_json::to_value(op).unwrap()).unwrap();
    let operation = host.operation();
    host.send(operation, &op, &guest, &|_, _| true).unwrap();
    let reach = Reach::OwnerOnly;
    host.ask(Op::SetReach { block, reach }).unwrap();
    let again = host.send(operation, &op, &guest, &|_, _| true).unwrap();
    assert!(again.again);
}

/// The two ways a listener could learn a hidden key by asking about what it
/// was told.
#[test]
fn what_shows_a_listener_nothing_names_no_request() {
    let mut host = Host::new();
    let reaches = [Reach::Granted, Reach::OwnerOnly];
    let (key, blocks) = session(&mut host, "half", &reaches);
    let guest = Viewer::only(&|_| true, &is_shared);
    let close = |target, undo_for_ms| Op::Close {
        target,
        undo_for_ms,
        only_if_empty: false,
        force: false,
    };
    let hidden = host
        .ask(close(CloseTarget::Block(blocks[1]), 5000))
        .unwrap();
    let sent = hidden.told_all(&host, &guest);
    assert!(sent.iter().all(|sent| sent.operation.is_none()), "{sent:?}");
    // And if it had the id, there is nothing by it.
    let undo = wire::Op::UndoClose {
        close: Some(wire::OperationId::from_bytes(*hidden.operation.as_bytes())),
    };
    let operation = host.operation();
    let told = host
        .send(operation, &undo, &guest, &|_, _| true)
        .unwrap_err();
    assert_eq!(told.refusal.reason, "not_found");
    // Closing what holds a hidden block says that one is in the way.
    let op = close(CloseTarget::Session(key), 0);
    let op = serde_json::from_value(serde_json::to_value(op).unwrap()).unwrap();
    let operation = host.operation();
    let told = host.send(operation, &op, &guest, &|_, _| true).unwrap_err();
    assert_eq!(told.refusal.reason, "not_allowed");
    assert!(!format!("{told:?}").contains(&blocks[1].to_string()));
}
