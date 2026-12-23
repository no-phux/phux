//! What is bound to a block that is on its way out does not keep a tab.

use phux_core::block::{BlockKey, NewBlock, OnEnd, Op, Refusal, Side, TabKey};

use super::host::{Host, LOCAL, beside, new_block, new_tab};

fn stop(host: &Host, block: BlockKey) -> Op {
    Op::StopRun {
        block,
        run: host.run(block),
        force: false,
    }
}

/// A block in a tab of its own, and one bound to it in another, locked tab.
fn apart(on_end: OnEnd) -> (Host, BlockKey, BlockKey, TabKey) {
    let mut host = Host::new();
    let session = host.work();
    let lead = NewBlock {
        on_end,
        ..new_block(LOCAL)
    };
    let lead = host.open(lead, new_tab(session));
    let bound = NewBlock {
        bound_to: Some(lead),
        ..new_block(LOCAL)
    };
    let bound = host.open(bound, new_tab(session));
    let tab = host.tab(bound);
    host.ok(Op::TabLock { tab, locked: true });
    (host, lead, bound, tab)
}

#[test]
fn stopping_a_block_may_not_empty_the_locked_tab_of_one_bound_to_it() {
    let (mut host, lead, bound, tab) = apart(OnEnd::Remove);
    let op = stop(&host, lead);
    assert_eq!(host.refused(op), Refusal::TabLocked(tab));
    // With another in the tab it may.
    let other = host.block(beside(bound, Side::Right));
    let op = stop(&host, lead);
    host.ok(op);
    // That one is all that keeps it now.
    let op = stop(&host, other);
    assert_eq!(host.refused(op), Refusal::TabLocked(tab));
}

#[test]
fn what_is_bound_to_a_kept_block_stays() {
    let (mut host, lead, ..) = apart(OnEnd::Keep);
    let op = stop(&host, lead);
    host.ok(op);
}
