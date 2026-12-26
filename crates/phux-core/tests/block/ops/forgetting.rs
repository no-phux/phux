//! What is no longer shared leaves its name nowhere.

use phux_core::block::{
    Caller, Claim, CloseTarget, Delta, Event, Gone, LayoutNode, NewBlock, NewStack, NewTab, Op,
    Outcome, Refusal, Role, RunState, Withdrawn, write_row,
};
use phux_core::{Attrs, SessionLifetime};

use super::host::{
    Host, LOCAL, OUTSIDE, announced, close, creator, detached, from_block, new_block, new_tab, open,
};

#[test]
fn what_is_taken_back_leaves_no_name_behind() {
    let mut host = Host::new();
    let session = host.work();
    let secret = "layoffs in march";
    let talk = NewBlock {
        name: Some(secret.to_owned()),
        ..announced("talk")
    };
    let talk = host.announce(talk, detached(session));
    host.ok(Op::BlockRename {
        block: talk,
        name: Some(format!("{secret}, again")),
        apart: false,
    });
    host.ok(Op::BlockRename {
        block: talk,
        name: Some("plain".to_owned()),
        apart: false,
    });
    let caller = phux_core::block::Caller {
        label: Some(secret.to_owned()),
        ..from_block(talk)
    };
    let helper = host
        .try_as(&caller, open(new_block(LOCAL), detached(session)))
        .unwrap();
    let helper = helper.reply.blocks[0].block;
    let run = host.run(talk);
    host.report(Op::RunLost { block: talk, run });

    let everything = |host: &Host| {
        let rows = host.model.clone().into_rows();
        let blocks = rows.blocks.iter().map(|row| write_row(row).unwrap());
        let receipts = rows.receipts.iter().map(|row| write_row(row).unwrap());
        let externals = rows.externals.iter().map(|row| write_row(row).unwrap());
        blocks.chain(receipts).chain(externals).collect::<String>()
    };
    assert!(everything(&host).contains(secret));
    // Its creator is back, and nobody holds the run.
    host.register(OUTSIDE, 4);
    let withdrawn = host
        .try_as(
            &creator(OUTSIDE, 4),
            Op::Withdraw {
                block: talk,
                why: Withdrawn::NotShared,
            },
        )
        .unwrap();
    assert!(
        withdrawn
            .transition
            .events
            .contains(&Event::Left(talk, Gone::Withdrawn))
    );
    assert!(withdrawn.effects.is_empty(), "it goes on where it lives");
    assert!(!everything(&host).contains(secret), "{}", everything(&host));
    assert!(host.model.block(helper).is_some());

    // Shared again, it comes back. Someone closing it is another matter.
    assert_eq!(host.announce(announced("talk"), detached(session)), talk);
    host.ok(close(CloseTarget::Block(talk), 0));
    host.try_as(
        &creator(OUTSIDE, 4),
        Op::Withdraw {
            block: talk,
            why: Withdrawn::NotShared,
        },
    )
    .unwrap();
    assert_eq!(
        host.model.stops().count(),
        0,
        "it says there is nothing to stop"
    );
    let nobody = Op::Withdraw {
        why: Withdrawn::NotShared,
        block: crate::support::block_key(9),
    };
    assert!(matches!(
        host.try_as(&creator(OUTSIDE, 4), nobody),
        Err(Refusal::NotFound(_))
    ));
}

#[test]
fn only_what_is_no_longer_shared_loses_its_name() {
    let ended = Withdrawn::Ended {
        outcome: Outcome::Finished { ok: true }.into(),
    };
    for why in [ended.clone(), Withdrawn::Archived, Withdrawn::NotShared] {
        let mut host = Host::new();
        let session = host.work();
        let talk = host.announce(announced("talk"), detached(session));
        let rename = Op::BlockRename {
            block: talk,
            name: Some("secret plan".to_owned()),
            apart: false,
        };
        host.ok(rename);
        let withdraw = Op::Withdraw {
            block: talk,
            why: why.clone(),
        };
        let done = host.try_as(&creator(OUTSIDE, 3), withdraw).unwrap();
        assert!(host.model.block(talk).is_none());
        assert_eq!(host.model.stops().count(), 0);
        let gone = if why == ended {
            Gone::Ended
        } else {
            Gone::Withdrawn
        };
        assert!(done.transition.events.contains(&Event::Left(talk, gone)));
        let receipts = host.model.clone().into_rows().receipts;
        let remembered = receipts
            .iter()
            .any(|row| write_row(row).unwrap().contains("secret plan"));
        assert_eq!(remembered, why != Withdrawn::NotShared, "{why:?}");
        let past = done.transition.deltas.iter().find_map(|delta| match delta {
            Delta::PastRun(block, run) => Some((*block, run.state, run.outcome.clone())),
            _ => None,
        });
        let kept = Some((
            talk,
            RunState::Ended,
            Some(Outcome::Finished { ok: true }.into()),
        ));
        assert_eq!(past, kept.filter(|_| why == ended));
    }
}

/// Every row of a host, as the store has it.
fn stored(host: &Host) -> Vec<String> {
    let rows = host.model.clone().into_rows();
    let mut all = Vec::new();
    macro_rules! texts {
            ($($rows:ident)*) => {$(
                all.extend(rows.$rows.iter().map(|row| write_row(row).unwrap()));
            )*};
        }
    texts!(sessions tabs blocks closes owed stops externals receipts);
    all
}

/// Every way a block's name gets into something stored. After it is no longer
/// shared, none of them has it.
#[test]
fn nothing_stored_names_a_block_that_is_not_shared() {
    let secret = "layoffs in march";
    let mut host = Host::new();
    let session = host.work();
    let talk = NewBlock {
        name: Some(secret.to_owned()),
        ..announced("talk")
    };
    let talk = host.announce(talk, detached(session));
    let known = Caller {
        label: Some(secret.to_owned()),
        ..from_block(talk)
    };
    let for_talk = || {
        Role::One(Claim {
            party: known.attribution().party.known().unwrap().clone(),
            label: Some(secret.to_owned()),
        })
    };
    let helper = || NewBlock {
        acts_for: Some(for_talk()),
        ..new_block(LOCAL)
    };
    let tab = || NewTab {
        name: None,
        locked: false,
        layout: LayoutNode::Leaf(NewStack {
            blocks: vec![helper()],
            front: 0,
        }),
    };
    // By name in what it asked, and as who asked.
    host.try_as(&known, open(helper(), new_tab(session)))
        .unwrap();
    host.try_as(&known, open(new_block(LOCAL), new_tab(session)))
        .unwrap();
    let in_tab = Op::TabOpen {
        session,
        index: None,
        tab: tab(),
    };
    host.try_as(&known, in_tab).unwrap();
    for ensure in [false, true] {
        let (name, lifetime) = (format!("more {ensure}"), SessionLifetime::Persistent);
        let (attrs, tabs) = (Attrs::default(), vec![tab()]);
        let make = if ensure {
            Op::SessionEnsure {
                name,
                lifetime,
                attrs,
                tabs,
            }
        } else {
            Op::SessionCreate {
                name,
                lifetime,
                attrs,
                tabs,
            }
        };
        host.try_as(&known, make).unwrap();
    }
    // Its creator says of another block of its own whose work that does.
    let other = host.announce(announced("other"), detached(session));
    let works_for = Op::SetActsFor {
        block: other,
        acts_for: for_talk(),
    };
    host.try_as(&creator(OUTSIDE, 3), works_for).unwrap();
    // Named, named back, and that undone.
    let rename = |name: &str| Op::BlockRename {
        block: talk,
        name: Some(name.to_owned()),
        apart: false,
    };
    host.ok(rename("plain"));
    let back = host.ok(rename(secret)).operation;
    host.ok(Op::Undo { original: back });
    // A close it asked for, still pending, and one that ended a run.
    let shell = host.block(new_tab(session));
    host.try_as(&known, close(CloseTarget::Block(shell), 60_000))
        .unwrap();
    let shell = host.block(new_tab(session));
    host.try_as(&known, close(CloseTarget::Block(shell), 0))
        .unwrap();

    let naming = |host: &Host| stored(host).iter().filter(|t| t.contains(secret)).count();
    assert!(naming(&host) > 12, "{}", naming(&host));
    let withdraw = Op::Withdraw {
        block: talk,
        why: Withdrawn::NotShared,
    };
    let done = host.try_as(&creator(OUTSIDE, 3), withdraw).unwrap();
    let left = stored(&host);
    let left: Vec<_> = left.iter().filter(|text| text.contains(secret)).collect();
    assert!(left.is_empty(), "{left:#?}");
    // Nor does what goes to the store, the journal and the creators say it.
    let told = format!("{done:?}");
    assert!(!told.contains(secret), "{told}");
}
