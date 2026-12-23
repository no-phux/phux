//! What a model says about where blocks are and what ends together.

use phux_core::block::{
    CloseTarget, Evidence, Extra, Facts, Home, NoPosition, Party, PendingClose, Place, Rows, Side,
    Why,
};
use phux_core::{OperationId, SessionLifetime, Stamp};

use crate::support::{
    FAR, INTAKE, acts_for, block_key, block_mut, detached, here, leaf, load, party, row, rows,
    session_key, stack, tab_key,
};

fn close(rows: &mut Rows, target: CloseTarget) {
    let n = u8::try_from(rows.closes.len()).unwrap();
    rows.closes.push(PendingClose {
        close: OperationId::from_bytes([n; 16]),
        by: party(Party::Unknown, Evidence::Unconfirmed).into(),
        target,
        asked: Stamp(1),
        until: Stamp(9),
        force: false,
        extra: Extra::new(),
    });
}

fn right_of(rows: Rows, n: u8) -> Result<Vec<Vec<u8>>, NoPosition> {
    let found = load(rows).neighbors(block_key(n), Side::Right)?;
    let ids = |s: &phux_core::block::Stack| s.blocks().iter().map(|b| b.as_bytes()[0]).collect();
    Ok(found.iter().map(ids).collect())
}

#[test]
fn a_block_is_in_one_place() {
    let model = load(rows(vec![stack(&[1, 2], 0), leaf(3)], &[4]));
    let place = |n| model.place(block_key(n));
    assert_eq!(place(2), Some(Place::Tab(tab_key(1))), "behind the front");
    assert_eq!(place(3), Some(Place::Tab(tab_key(2))));
    assert_eq!(place(4), Some(Place::Detached(detached(Why::NotPlaced))));
    assert_eq!(place(9), None);
    assert_eq!(model.tab(tab_key(1)).unwrap().blocks().count(), 2);
    assert_eq!(model.blocks_of(session_key(1)).count(), 4);
}

#[test]
fn a_model_writes_the_rows_it_read() {
    let rows = rows(vec![row(5000, leaf(1), leaf(2))], &[4]);
    let mut read = rows.clone();
    read.blocks.sort_by_key(|b| b.key);
    assert_eq!(load(rows).into_rows(), read);
}

#[test]
fn only_a_binding_ties_two_lives_together() {
    let mut rows = rows(vec![row(5000, leaf(1), leaf(2))], &[3, 4, 5, 6]);
    // Block 1 started 3, 3 works for it and runs in it.
    let three = block_mut(&mut rows, 3);
    three.started_by = party(Party::Block(here(1)), Evidence::Issued).into();
    three.acts_for = acts_for(1);
    three.runs_in = Some(here(1));
    three.detached = Some(
        detached(Why::ShownWith {
            block: block_key(1),
        })
        .into(),
    );
    // 4 is bound to it, 5 to 4, and 6 only to 3.
    block_mut(&mut rows, 4).bound_to = Some(block_key(1));
    block_mut(&mut rows, 5).bound_to = Some(block_key(4));
    block_mut(&mut rows, 6).bound_to = Some(block_key(3));
    close(&mut rows, CloseTarget::Block(block_key(1)));
    let model = load(rows);
    assert_eq!(model.with_bound(block_key(1)), [1, 4, 5].map(block_key));
    for (n, closing) in [
        (1, true),
        (2, false),
        (3, false),
        (4, true),
        (5, true),
        (6, false),
    ] {
        assert_eq!(model.is_closing(block_key(n)), closing, "block {n}");
    }
}

#[test]
fn an_agent_needs_no_other_block() {
    // What a creator nobody here knows announces: nothing to run in, nothing
    // to be bound to, in the intake session or in a tab.
    let mut rows = rows(vec![leaf(1)], &[2]);
    for n in [1, 2] {
        block_mut(&mut rows, n).facts = Facts::UNSEEN.into();
        block_mut(&mut rows, n).home = Home::Here;
    }
    block_mut(&mut rows, 2).session = INTAKE;
    let model = load(rows);
    assert_eq!(model.place(block_key(1)), Some(Place::Tab(tab_key(1))));
    let alone = model.neighbors(block_key(2), Side::Right);
    assert_eq!(alone, Err(NoPosition::NoPlace(block_key(2))));
}

#[test]
fn detached_remote_and_closing_blocks_keep_an_ephemeral_session() {
    let mut detached_only = rows(vec![], &[1]);
    detached_only.sessions[1].lifetime = SessionLifetime::Ephemeral;
    load(detached_only.clone());
    block_mut(&mut detached_only, 1).home = Home::On(FAR);
    close(&mut detached_only, CloseTarget::Block(block_key(1)));
    load(detached_only);
}

#[test]
fn a_close_covers_what_it_names_and_what_is_bound_to_it() {
    let closing = |target| {
        let mut rows = rows(vec![stack(&[1, 2], 0), leaf(3)], &[4, 5]);
        block_mut(&mut rows, 4).bound_to = Some(block_key(2));
        close(&mut rows, target);
        let model = load(rows);
        [1, 2, 3, 4, 5].map(|n| model.is_closing(block_key(n)))
    };
    let tab = closing(CloseTarget::Tab(tab_key(1)));
    assert_eq!(tab, [true, true, false, true, false]);
    let block = closing(CloseTarget::Block(block_key(1)));
    assert_eq!(block, [true, false, false, false, false]);
    assert_eq!(closing(CloseTarget::Session(session_key(1))), [true; 5]);
}

#[test]
fn a_closing_block_keeps_its_spot_and_is_not_drawn() {
    let layout = row(5000, leaf(1), row(5000, stack(&[2, 3], 0), leaf(4)));
    let mut rows = rows(vec![layout.clone()], &[]);
    assert_eq!(right_of(rows.clone(), 1), Ok(vec![vec![2, 3]]));
    close(&mut rows, CloseTarget::Block(block_key(2)));
    assert_eq!(right_of(rows.clone(), 1), Ok(vec![vec![3]]));
    close(&mut rows, CloseTarget::Block(block_key(3)));
    assert_eq!(right_of(rows.clone(), 1), Ok(vec![vec![4]]));
    let itself = Err(NoPosition::Closing(block_key(3)));
    assert_eq!(right_of(rows.clone(), 3), itself);
    let model = load(rows.clone());
    assert_eq!(model.tab(tab_key(1)).unwrap().layout, layout);
    assert_eq!(model.drawn(tab_key(1)), Some(row(5000, leaf(1), leaf(4))));
    close(&mut rows, CloseTarget::Tab(tab_key(1)));
    assert_eq!(load(rows).drawn(tab_key(1)), None);
}

#[test]
fn a_detached_block_looks_from_the_spot_it_is_seen_in() {
    let base = || {
        rows(
            vec![row(5000, leaf(1), leaf(2)), row(5000, leaf(3), leaf(4))],
            &[5, 6],
        )
    };
    let mut runs_in = base();
    block_mut(&mut runs_in, 5).runs_in = Some(here(1));
    assert_eq!(right_of(runs_in.clone(), 5), Ok(vec![vec![2]]));

    let mut shown_with = runs_in;
    let why = Why::ShownWith {
        block: block_key(3),
    };
    block_mut(&mut shown_with, 5).detached = Some(detached(why).into());
    assert_eq!(
        right_of(shown_with, 5),
        Ok(vec![vec![4]]),
        "where it is drawn"
    );

    let mut borrowed = base();
    let mut far = here(1);
    far.host = FAR;
    block_mut(&mut borrowed, 1).home = Home::On(FAR);
    block_mut(&mut borrowed, 1).borrowed = true;
    block_mut(&mut borrowed, 5).runs_in = Some(far);
    let found = right_of(borrowed.clone(), 5);
    assert_eq!(found, Ok(vec![vec![2]]), "in a block of another host");
    block_mut(&mut borrowed, 5).runs_in = Some(here(1));
    let wrong_host = Err(NoPosition::NoPlace(block_key(5)));
    assert_eq!(right_of(borrowed, 5), wrong_host);

    let mut through = base();
    block_mut(&mut through, 5).runs_in = Some(here(6));
    block_mut(&mut through, 6).runs_in = Some(here(3));
    assert_eq!(right_of(through, 5), Ok(vec![vec![4]]));
}

#[test]
fn a_block_with_no_spot_says_so() {
    let nowhere = |change: fn(&mut Rows)| {
        let mut rows = rows(vec![row(5000, leaf(1), leaf(2))], &[5, 6]);
        change(&mut rows);
        right_of(rows, 5)
    };
    let no_place = Err(NoPosition::NoPlace(block_key(5)));
    assert_eq!(nowhere(|_| {}), no_place);
    // A loop of relations ends.
    let looped = nowhere(|r| {
        block_mut(r, 5).runs_in = Some(here(6));
        block_mut(r, 6).runs_in = Some(here(5));
    });
    assert_eq!(looped, no_place);
    // This host's block 1 is not the far host's, though the keys match.
    let elsewhere = nowhere(|r| {
        let mut other = here(1);
        other.host = FAR;
        block_mut(r, 5).runs_in = Some(other);
    });
    assert_eq!(elsewhere, no_place);
    let gone = right_of(rows(vec![leaf(1)], &[]), 9);
    assert_eq!(gone, Err(NoPosition::Unknown(block_key(9))));
}
