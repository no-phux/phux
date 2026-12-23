//! Retries and what a receipt keeps.

use phux_core::block::{Caller, CloseTarget, Command, NewBlock, Op, Refusal, Rows, write_row};
use phux_core::{Actor, PrincipalId, SessionLifetime, Stamp};
use sha2::{Digest, Sha256};

use super::host::{Host, LOCAL, close, new_block, new_tab, open, owner};

#[test]
fn receipts_never_hold_options() {
    // The options never reach the model: only their digest does.
    let secret = "TOKEN=hunter2";
    let digest = |text: &str| <[u8; 32]>::from(Sha256::digest(text));
    let mut host = Host::new();
    let session = host.work();
    let new = NewBlock {
        options_digest: digest(secret),
        ..new_block(LOCAL)
    };
    let operation = host.operation();
    let command = Command {
        operation,
        op: open(new.clone(), new_tab(session)),
    };
    let first = host.send(&owner(), &command).unwrap();
    let receipt = first.transition.receipt.as_ref().unwrap();
    let stored = write_row(receipt).unwrap();
    assert!(!stored.contains("hunter2"));
    assert!(!format!("{first:?}").contains("hunter2"));

    // Different options under the same id are a different request.
    let other = NewBlock {
        options_digest: digest("TOKEN=other"),
        ..new
    };
    let other = Command {
        operation,
        op: open(other, new_tab(session)),
    };
    assert_eq!(host.send(&owner(), &other).unwrap_err(), Refusal::Reused);
}

#[test]
fn a_retry_gets_the_first_answer_whatever_changed_since() {
    let mut host = Host::new();
    let session = host.work();
    let operation = host.operation();
    let command = Command {
        operation,
        op: open(new_block(LOCAL), new_tab(session)),
    };
    let first = host.send(&owner(), &command).unwrap();
    let block = first.reply.blocks[0].block;
    host.started(block);
    host.ok(close(CloseTarget::Block(block), 0));
    // The creator changed what it declares, and is gone.
    host.facts.placeable = false;
    host.creators.clear();
    let again = host.send(&owner(), &command).unwrap();
    assert!(again.replayed);
    assert_eq!(again.reply, first.reply);
    assert_eq!(host.model.blocks().count(), 0);

    let stranger = Caller {
        actor: Actor {
            principal: PrincipalId::Credential("ci".to_owned()),
            ..Actor::owner()
        },
        ..owner()
    };
    assert_eq!(host.send(&stranger, &command).unwrap_err(), Refusal::Reused);
    // A refusal is not an answer: the same request may work later.
    let retry = Command {
        operation: host.operation(),
        op: open(new_block(LOCAL), new_tab(session)),
    };
    assert!(host.send(&owner(), &retry).is_err());
    host.facts.placeable = true;
    host.register(LOCAL, 9);
    assert!(!host.send(&owner(), &retry).unwrap().replayed);
}

/// As if none were young.
const LATE: Stamp = Stamp(u64::MAX);

#[test]
fn receipts_are_forgotten_oldest_first() {
    let mut host = Host::new();
    let mut made = Vec::new();
    for n in 0..5 {
        let operation = host.operation();
        let op = Op::SessionEnsure {
            name: format!("s{n}"),
            lifetime: SessionLifetime::Persistent,
            attrs: phux_core::Attrs::default(),
            tabs: Vec::new(),
        };
        host.send(&owner(), &Command { operation, op }).unwrap();
        made.push((operation, Stamp(host.now)));
    }
    let ids: Vec<_> = made.iter().map(|(id, _)| *id).collect();
    assert_eq!(host.model.prune_receipts(made[2].1, 10, LATE), ids[..2]);
    assert_eq!(host.model.prune_receipts(Stamp(0), 1, LATE), ids[2..4]);
    assert!(host.model.receipt(ids[4]).is_some());
    let rows: Rows = host.model.clone().into_rows();
    assert_eq!(rows.receipts.len(), 1);
    // Old ones count towards the ones to drop.
    let mut host = Host::new();
    for n in 0..5 {
        host.session(&format!("s{n}"), SessionLifetime::Persistent, Vec::new());
    }
    assert_eq!(
        host.model
            .prune_receipts(Stamp(host.now - 2), 3, LATE)
            .len(),
        2
    );
}

/// However many there are: whoever sent one may still send it again.
#[test]
fn a_young_receipt_is_never_dropped_for_the_number() {
    let mut host = Host::new();
    let mut at = Vec::new();
    for n in 0..5 {
        host.session(&format!("s{n}"), SessionLifetime::Persistent, Vec::new());
        at.push(Stamp(host.now));
    }
    let ages = |host: &Host| {
        let rows: Rows = host.model.clone().into_rows();
        let mut ages: Vec<_> = rows.receipts.iter().map(|receipt| receipt.at).collect();
        ages.sort();
        ages
    };
    assert_eq!(host.model.prune_receipts(Stamp(0), 1, at[2]).len(), 2);
    assert_eq!(ages(&host), at[2..]);
    // One past its time goes anyway.
    assert_eq!(host.model.prune_receipts(at[3], 9, at[0]).len(), 1);
    assert_eq!(ages(&host), at[3..]);
}

#[test]
fn ensuring_a_session_finds_the_one_that_is_there() {
    let mut host = Host::new();
    let ensure = Op::SessionEnsure {
        name: "work".to_owned(),
        lifetime: SessionLifetime::Persistent,
        attrs: phux_core::Attrs::default(),
        tabs: vec![phux_core::block::NewTab {
            name: None,
            locked: false,
            layout: super::host::stack_of(vec![new_block(LOCAL)], 0),
        }],
    };
    let made = host.ok(ensure.clone());
    let found = host.ok(ensure);
    assert!(made.reply.made && !found.reply.made);
    assert_eq!(made.reply.session, found.reply.session);
    assert!(found.transition.deltas.is_empty() && found.effects.is_empty());
    assert_eq!(host.model.blocks().count(), 1);
}
