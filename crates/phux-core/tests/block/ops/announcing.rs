//! What a creator may say about a block, and what stays someone else's.

use std::collections::BTreeSet;

use phux_core::block::{
    ActsFor, Block, BlockRef, Claim, CloseTarget, Delta, Event, Evidence, Gone, Model, NewBlock,
    OnEnd, Op, Outcome, Party, PlaceAt, Reach, Record, Refusal, Role, Rows, RunState, StartNow,
    Why, Withdrawn, read_row, write_row,
};
use phux_core::{Revision, Verb};

use super::host::{
    Host, LOCAL, OUTSIDE, announced, close, creator, detached, from_block, new_block, new_tab, open,
};
use crate::support::{FAR, HOST, INTAKE};

#[test]
fn a_reconnect_never_undoes_what_a_person_chose() {
    let mut host = Host::new();
    let says = |name: &str| NewBlock {
        name: Some(name.to_owned()),
        ..announced("talk")
    };
    let talk = host.announce(says("draft"), detached(INTAKE));
    let block = |host: &Host| host.model.block(talk).unwrap().clone();
    host.announce(says("release"), detached(INTAKE));
    assert_eq!(
        block(&host).name.as_deref(),
        Some("release"),
        "nobody chose yet"
    );
    let renamed = host.ok(Op::BlockRename {
        block: talk,
        name: Some("mine".to_owned()),
    });
    let hidden = host.ok(Op::SetReach {
        block: talk,
        reach: Reach::OwnerOnly,
    });
    host.announce(says("other"), detached(INTAKE));
    let after = block(&host);
    assert_eq!(
        (after.name.as_deref(), after.reach),
        (Some("mine"), Reach::OwnerOnly)
    );
    // The creator asking for it in so many words is the creator still.
    let rename = Op::BlockRename {
        block: talk,
        name: Some("theirs".to_owned()),
    };
    host.try_as(&creator(OUTSIDE, 3), rename).unwrap();
    assert_eq!(block(&host).name.as_deref(), Some("mine"));
    // Undoing the choice gives it back.
    host.ok(Op::Undo {
        original: hidden.operation,
    });
    host.ok(Op::Undo {
        original: renamed.operation,
    });
    host.announce(says("other"), detached(INTAKE));
    let after = block(&host);
    assert_eq!(
        (after.name.as_deref(), after.reach),
        (Some("other"), Reach::Granted)
    );
}

#[test]
fn a_row_from_a_newer_build_changes_only_its_run() {
    let mut host = Host::new();
    let talk = host.announce(announced("talk"), detached(INTAKE));
    let run = host.run(talk);
    host.report(Op::RunLost { block: talk, run });
    let mut rows: Rows = host.model.clone().into_rows();
    rows.blocks[0].needs = BTreeSet::from(["zoom/1".to_owned()]);
    host.model = Model::load(rows).unwrap();
    let before = host.model.block(talk).unwrap().clone();
    let says = NewBlock {
        name: Some("x".to_owned()),
        reach: Reach::OwnerOnly,
        ..announced("talk")
    };
    host.announce(says, detached(INTAKE));
    let after = host.model.block(talk).unwrap();
    assert_eq!(
        (&after.name, after.reach, &after.acts_for),
        (&before.name, before.reach, &before.acts_for)
    );
    assert_eq!(after.run.as_ref().unwrap().state, RunState::Running);
}

#[test]
fn a_block_found_by_its_creators_id_is_asked_about() {
    let mut host = Host::new();
    let session = host.work();
    host.announce(announced("talk"), detached(INTAKE));
    let on = Record::External {
        creator: OUTSIDE.parse().unwrap(),
        id: "talk".parse().unwrap(),
    };
    host.forbidden = vec![(Verb::Observe, on.clone())];
    let asked = NewBlock {
        start: StartNow::Yes,
        ..announced("talk")
    };
    let refused = host.refused(open(asked, new_tab(session)));
    assert_eq!(
        refused,
        Refusal::Unauthorized {
            verb: Verb::Observe,
            on,
            bound_to: None
        }
    );
}

#[test]
fn opening_asks_about_the_parent_and_the_other_host() {
    let mut host = Host::new();
    let session = host.work();
    let parent = host.block(new_tab(session));
    let refused = |verb, on| Refusal::Unauthorized {
        verb,
        on,
        bound_to: None,
    };
    host.forbidden = vec![
        (Verb::Organize, Record::Block(parent)),
        (Verb::Create, Record::OtherHost(FAR)),
    ];
    let child = NewBlock {
        bound_to: Some(parent),
        ..new_block(LOCAL)
    };
    let on = Record::Block(parent);
    assert_eq!(
        host.refused(open(child, detached(session))),
        refused(Verb::Organize, on)
    );
    let far = Op::Open {
        block: Box::new(new_block(LOCAL)),
        at: new_tab(session),
        on: Some(FAR),
    };
    assert_eq!(
        host.refused(far),
        refused(Verb::Create, Record::OtherHost(FAR))
    );
}

#[test]
fn rebinding_asks_about_everything_it_moves() {
    let mut host = Host::new();
    let session = host.work();
    let other = host.session("other", phux_core::SessionLifetime::Persistent, Vec::new());
    let parent = host.block(new_tab(other));
    let talk = host.announce(announced("talk"), detached(session));
    let guest = NewBlock {
        bound_to: Some(talk),
        ..new_block(LOCAL)
    };
    let guest = host.open(guest, detached(session));
    let rebind = || Op::Rebind {
        block: talk,
        bound_to: Some(parent),
        runs_in: None,
    };
    let outside = creator(OUTSIDE, 3);
    for on in [
        Record::Block(parent),
        Record::Session(other),
        Record::Block(guest),
    ] {
        host.forbidden = vec![(Verb::Organize, on.clone())];
        let refused = host.try_as(&outside, rebind()).unwrap_err();
        assert_eq!(
            refused,
            Refusal::Unauthorized {
                verb: Verb::Organize,
                on,
                bound_to: None
            }
        );
    }
    host.forbidden.clear();
    host.try_as(&outside, rebind()).unwrap();
}

#[test]
fn a_block_is_not_drawn_in_one_of_another_session() {
    let mut host = Host::new();
    let session = host.work();
    let other = host.session("other", phux_core::SessionLifetime::Persistent, Vec::new());
    let far = host.block(new_tab(other));
    let old = host.block(new_tab(session));
    let bound = NewBlock {
        bound_to: Some(old),
        ..announced("talk")
    };
    let why = Why::ShownWith { block: old };
    let talk = host.announce(bound, PlaceAt::Detached { session, why });
    let runs_in = Some(BlockRef {
        host: HOST,
        block: far,
    });
    let rebind = Op::Rebind {
        block: talk,
        bound_to: None,
        runs_in,
    };
    host.try_as(&creator(OUTSIDE, 3), rebind).unwrap();
    let block = host.model.block(talk).unwrap();
    assert_eq!((block.session, block.runs_in), (session, runs_in));
    assert_eq!(block.detached.as_ref().unwrap().why, Why::NotPlaced.into());
}

#[test]
fn a_block_that_returns_goes_on_from_its_old_revision() {
    let mut host = Host::new();
    let talk = host.announce(announced("talk"), detached(INTAKE));
    host.ok(Op::BlockRename {
        block: talk,
        name: Some("a".to_owned()),
    });
    let last = host.model.block(talk).unwrap().revision;
    host.ended(talk, Outcome::Finished { ok: true });
    host.announce(announced("talk"), detached(INTAKE));
    assert!(host.model.block(talk).unwrap().revision > last);
    assert!(last > Revision::FIRST);
}

#[test]
fn an_id_that_means_another_block_is_refused_by_that_name() {
    let mut host = Host::new();
    let talk = host.announce(announced("talk"), detached(INTAKE));
    let relayed = phux_core::block::Caller {
        evidence: Evidence::Relayed { by: FAR },
        ..super::host::owner()
    };
    let key = Some(crate::support::block_key(0xfe));
    let other = NewBlock {
        key,
        start: StartNow::Yes,
        ..announced("talk")
    };
    let other = open(other, detached(INTAKE));
    assert_eq!(
        host.try_as(&relayed, other.clone()).unwrap_err(),
        Refusal::IdTaken(talk)
    );
    host.ended(talk, Outcome::Finished { ok: true });
    assert_eq!(
        host.try_as(&relayed, other).unwrap_err(),
        Refusal::IdTaken(talk)
    );
}

#[test]
fn a_helper_that_reopens_its_lead_does_not_make_it_work_for_itself() {
    let mut host = Host::new();
    let session = host.work();
    let log = NewBlock {
        external: Some("log".parse().unwrap()),
        ..new_block(LOCAL)
    };
    let lead = host.open(log.clone(), new_tab(session));
    let party = Party::Block(BlockRef {
        host: HOST,
        block: lead,
    });
    let role = Role::One(Claim { party, label: None });
    let helper = NewBlock {
        acts_for: Some(role),
        ..new_block(LOCAL)
    };
    let helper = host
        .try_as(&from_block(lead), open(helper, detached(session)))
        .unwrap();
    let helper = helper.reply.blocks[0].block;
    host.ok(close(CloseTarget::Block(lead), 0));
    let back = host
        .try_as(&from_block(helper), open(log, new_tab(session)))
        .unwrap();
    assert_eq!(back.reply.blocks[0].block, lead);
    assert_eq!(
        host.model.block(lead).unwrap().acts_for,
        ActsFor::Unknown.into()
    );
}

#[test]
fn a_creator_vouches_only_for_its_own_blocks_and_people() {
    let mut host = Host::new();
    let session = host.work();
    let outside = |creator: &str| {
        Role::One(Claim {
            party: Party::Outside {
                creator: creator.parse().unwrap(),
                id: "u-1".parse().unwrap(),
                kind: phux_core::block::OutsideKind::Person.into(),
            },
            label: Some("Anna".to_owned()),
        })
    };
    let talk = NewBlock {
        acts_for: Some(outside(OUTSIDE)),
        ..announced("talk")
    };
    let talk = host.announce(talk, detached(session));
    let Some(ActsFor::One(who)) = host.model.block(talk).unwrap().acts_for.known() else {
        panic!("one party");
    };
    assert_eq!(
        who.evidence,
        Evidence::Vouched {
            by: OUTSIDE.parse().unwrap()
        }
        .into()
    );
    let by = creator(OUTSIDE, 3);
    let theirs = Op::SetActsFor {
        block: talk,
        acts_for: outside(LOCAL),
    };
    assert!(matches!(host.try_as(&by, theirs), Err(Refusal::Invalid(_))));
    // Of a block that runs elsewhere it knows nothing.
    let far = NewBlock {
        acts_for: Some(outside(OUTSIDE)),
        ..new_block(OUTSIDE)
    };
    let far = Op::Open {
        block: Box::new(far),
        at: new_tab(session),
        on: Some(FAR),
    };
    assert!(matches!(host.try_as(&by, far), Err(Refusal::Invalid(_))));
}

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
    });
    host.ok(Op::BlockRename {
        block: talk,
        name: Some("plain".to_owned()),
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
fn a_run_that_is_replaced_keeps_what_a_newer_build_said_of_it() {
    let mut host = Host::new();
    let session = host.work();
    let kept = NewBlock {
        on_end: OnEnd::Keep,
        ..new_block(LOCAL)
    };
    let key = host.open(kept, new_tab(session));
    let mut rows = host.model.clone().into_rows();
    let mut row = serde_json::to_value(&rows.blocks[0]).unwrap();
    row["run"]["later"] = serde_json::json!("x");
    let row: Block = read_row(&row.to_string()).unwrap();
    rows.blocks[0] = row;
    host.model = Model::load(rows).unwrap();
    host.ended(key, Outcome::Unobserved);
    let expected = host.model.block(key).unwrap().revision;
    let again = host.ok(Op::RunAgain {
        block: key,
        expected,
        options_digest: None,
    });
    let past = again
        .transition
        .deltas
        .iter()
        .find_map(|delta| match delta {
            phux_core::block::Delta::PastRun(_, run) => Some(run.extra["later"].clone()),
            _ => None,
        });
    assert_eq!(past, Some(serde_json::json!("x")));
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
