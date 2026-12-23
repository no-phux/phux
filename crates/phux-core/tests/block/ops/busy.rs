//! What one caller may ask in two hours, and that it is only that caller.

use phux_core::block::{
    BlockKey, Busy, Caller, CloseTarget, Command, Evidence, HostKey, KEPT_FOR_STOPPING, Model, Op,
    Receipt, YOUNG_MS, YOUNG_PER_CALLER, YOUNG_PER_HOST, Young,
};
use phux_core::{Actor, OperationId, PrincipalId, Stamp};

use super::host::{Host, announced, close, creator, detached, from_block, open, owner};
use crate::support::FAR;

const NOW: Stamp = Stamp(100 * YOUNG_MS);

/// Room for anything but closing and the like.
const USUAL: usize = YOUNG_PER_CALLER - KEPT_FOR_STOPPING;

/// Requests as one server gets them, without carrying any out.
struct Desk {
    model: Model,
    young: Young,
    /// A request, and the receipt of it.
    rename: Op,
    pattern: Receipt,
    close: Op,
    count: u128,
}

impl Desk {
    fn new() -> Self {
        let mut host = Host::new();
        let session = host.work();
        let rename = Op::SessionRename {
            session,
            name: "other".to_owned(),
        };
        let done = host.ok(rename.clone());
        Self {
            model: host.model,
            young: Young::default(),
            rename,
            pattern: done.transition.receipt.unwrap(),
            close: close(CloseTarget::Session(session), 0),
            count: 0,
        }
    }

    const fn operation(&mut self) -> OperationId {
        self.count += 1;
        OperationId::from_bytes(self.count.to_be_bytes())
    }

    fn receipt(&mut self, caller: &Caller, at: Stamp) -> Receipt {
        Receipt {
            operation: self.operation(),
            actor: caller.actor.clone(),
            block: caller.block,
            via: caller.via(),
            at,
            ..self.pattern.clone()
        }
    }

    /// `count` requests of `caller` were carried out at `at`.
    fn did(&mut self, caller: &Caller, count: usize, at: Stamp) {
        for _ in 0..count {
            let receipt = self.receipt(caller, at);
            self.young.note(&receipt, at);
        }
    }

    fn may(&mut self, caller: &Caller, op: &Op, now: Stamp) -> Result<(), Busy> {
        let command = Command {
            operation: self.operation(),
            op: op.clone(),
        };
        self.young.admit(&self.model, &command, caller, now)
    }

    /// Whether it may do anything, and whether it may still stop things.
    fn may_all(&mut self, caller: &Caller, now: Stamp) -> [bool; 2] {
        let ops = [self.rename.clone(), self.close.clone()];
        ops.map(|op| self.may(caller, &op, now).is_ok())
    }
}

fn credential(name: &str) -> Caller {
    Caller {
        actor: Actor {
            principal: PrincipalId::Credential(name.to_owned()),
            ..Actor::owner()
        },
        ..owner()
    }
}

fn through(by: HostKey, caller: Caller) -> Caller {
    Caller {
        evidence: Evidence::Relayed { by },
        ..caller
    }
}

const fn later(at: Stamp, by: u64) -> Stamp {
    Stamp(at.as_millis() + by)
}

#[test]
fn a_caller_with_too_many_young_receipts_is_told_busy_and_nobody_else_is() {
    let mut desk = Desk::new();
    let wild = from_block(BlockKey::from_bytes([5; 16]));
    desk.did(&wild, 1, NOW);
    let then = later(NOW, 1_000);
    desk.did(&wild, USUAL - 2, then);
    assert_eq!(desk.may_all(&wild, then), [true, true]);
    desk.did(&wild, 1, then);
    let rename = desk.rename.clone();
    let busy = desk.may(&wild, &rename, then).unwrap_err();
    // It is told when, and that is when it may.
    assert_eq!(busy.until, later(NOW, YOUNG_MS));
    assert_eq!(
        desk.may_all(&wild, Stamp(busy.until.as_millis() - 1)),
        [false, true]
    );
    // A person, another block, a key, somebody a key stands in for, and the
    // block of the same key that another host says asks.
    let mut delegate = credential("ci");
    delegate.actor.on_behalf_of = Some(PrincipalId::Owner);
    let others = [
        owner(),
        from_block(BlockKey::from_bytes([6; 16])),
        credential("ci"),
        delegate,
        through(FAR, wild.clone()),
    ];
    for other in &others {
        assert_eq!(desk.may_all(other, then), [true, true], "{other:?}");
    }
    assert_eq!(desk.may_all(&wild, busy.until), [true, true]);

    // A key that acts for somebody is not the key itself.
    let [_, _, key, delegate, _] = others;
    desk.did(&key, USUAL, then);
    assert_eq!(desk.may_all(&key, then), [false, true]);
    assert_eq!(desk.may_all(&delegate, then), [true, true]);
}

#[test]
fn whoever_is_busy_can_still_stop_things_and_hear_old_answers() {
    let mut desk = Desk::new();
    let wild = owner();
    desk.did(&wild, USUAL, NOW);
    assert_eq!(desk.may_all(&wild, NOW), [false, true]);
    // Each one more it does makes the wait for the rest longer.
    let rename = desk.rename.clone();
    let then = later(NOW, 9);
    desk.did(&wild, USUAL, then);
    let busy = desk.may(&wild, &rename, then).unwrap_err();
    assert_eq!(busy.until, later(then, YOUNG_MS));
    let mut desk = Desk::new();
    desk.did(&wild, YOUNG_PER_CALLER - 1, NOW);
    assert_eq!(desk.may_all(&wild, NOW), [false, true]);
    desk.did(&wild, 1, NOW);
    assert_eq!(desk.may_all(&wild, NOW), [false, false]);

    // What was answered is answered again.
    let again = Command {
        operation: desk.pattern.operation,
        op: desk.rename.clone(),
    };
    assert_eq!(desk.young.admit(&desk.model, &again, &wild, NOW), Ok(()));
    // The server's own requests and what a creator reports leave none.
    assert_eq!(desk.may_all(&Caller::server(), NOW), [true, true]);
    let report = open(announced("x"), detached(crate::support::INTAKE));
    assert_eq!(
        desk.may(&creator(super::host::OUTSIDE, 1), &report, NOW),
        Ok(())
    );
    let empty = format!("{:?}", Young::default());
    let mut young = Young::default();
    young.note(&desk.receipt(&Caller::server(), NOW), NOW);
    assert_eq!(format!("{young:?}"), empty);
}

/// Another host says who asks, so it could make up a name each time.
#[test]
fn the_callers_of_one_host_share_a_limit() {
    let mut desk = Desk::new();
    let made_up = |n: usize| through(FAR, credential(&format!("nobody {n}")));
    for n in 0..YOUNG_PER_HOST - KEPT_FOR_STOPPING {
        desk.did(&made_up(n), 1, NOW);
    }
    let next = made_up(usize::MAX);
    assert_eq!(desk.may_all(&next, NOW), [false, true]);
    for n in 0..KEPT_FOR_STOPPING {
        desk.did(&made_up(n), 1, NOW);
    }
    assert_eq!(desk.may_all(&next, NOW), [false, false]);
    let elsewhere = through(HostKey::from_bytes([0x77; 16]), credential("nobody 0"));
    for other in [owner(), credential("nobody 0"), elsewhere] {
        assert_eq!(desk.may_all(&other, NOW), [true, true], "{other:?}");
    }
    assert_eq!(desk.may_all(&next, later(NOW, YOUNG_MS)), [true, true]);
}

/// All of it is in the receipts, so a restart forgets nothing.
#[test]
fn a_restart_forgets_nobodys_count() {
    let mut desk = Desk::new();
    let far = through(FAR, credential("ci"));
    let mut rows = desk.model.clone().into_rows();
    rows.receipts.clear();
    let old = Stamp(NOW.as_millis() - YOUNG_MS);
    for (caller, count, at) in [(far.clone(), USUAL, NOW), (owner(), USUAL, old)] {
        for _ in 0..count {
            let receipt = desk.receipt(&caller, at);
            // As it comes back from a store.
            let text = phux_core::block::write_row(&receipt).unwrap();
            rows.receipts
                .push(phux_core::block::read_row(&text).unwrap());
        }
    }
    desk.model = Model::load(rows).unwrap();
    desk.young = Young::of(&desk.model, NOW);
    assert_eq!(desk.may_all(&far, NOW), [false, true]);
    assert_eq!(desk.may_all(&credential("ci"), NOW), [true, true]);
    assert_eq!(desk.may_all(&owner(), NOW), [true, true]);
    // For its host too.
    for n in 0..YOUNG_PER_HOST - KEPT_FOR_STOPPING - USUAL {
        desk.did(&through(FAR, credential(&format!("nobody {n}"))), 1, NOW);
    }
    let next = through(FAR, credential("somebody"));
    assert_eq!(desk.may_all(&next, NOW), [false, true]);
}

#[test]
fn a_receipt_says_which_host_passed_the_request_on() {
    let mut host = Host::new();
    let session = host.work();
    for (n, caller) in [owner(), through(FAR, owner())].into_iter().enumerate() {
        let command = Command {
            operation: host.operation(),
            op: Op::SessionRename {
                session,
                name: format!("name {n}"),
            },
        };
        let done = host.send(&caller, &command).unwrap();
        let via = done.transition.receipt.map(|receipt| receipt.via);
        assert_eq!(via, Some(caller.via()));
    }
}

/// Nobody waits for a year because the clock was once a year ahead.
#[test]
fn a_clock_that_was_ahead_costs_two_hours_at_most() {
    let mut desk = Desk::new();
    let ahead = later(NOW, 1000 * YOUNG_MS);
    desk.did(&owner(), USUAL, ahead);
    let rename = desk.rename.clone();
    let busy = desk.may(&owner(), &rename, NOW).unwrap_err();
    assert_eq!(busy.until, later(NOW, YOUNG_MS));
    // Also when it was only read after the clock was put right.
    let receipt = desk.receipt(&owner(), ahead);
    let mut young = Young::default();
    for _ in 0..USUAL {
        young.note(&receipt, NOW);
    }
    desk.young = young;
    assert_eq!(desk.may(&owner(), &rename, NOW).unwrap_err(), busy);
    assert_eq!(desk.may_all(&owner(), busy.until), [true, true]);
}

/// Requests that go wrong leave nothing behind, and old ones neither.
#[test]
fn nothing_is_kept_of_whoever_is_done() {
    let mut desk = Desk::new();
    for n in 0..50 {
        desk.did(&through(FAR, credential(&format!("{n}"))), 1, NOW);
    }
    let _ = desk.may_all(&owner(), later(NOW, YOUNG_MS));
    assert_eq!(
        format!("{:?}", desk.young),
        format!("{:?}", Young::default())
    );
}
