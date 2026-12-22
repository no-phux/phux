//! Blocks that lead back to themselves.

use super::*;

#[test]
fn every_block_in_a_longer_loop_is_named() {
    let named = |change: fn(&mut Rows), rule: &Rule| {
        let expected = [1, 2, 3].map(|n| Broken {
            record: a_block(n),
            rule: rule.clone(),
        });
        assert_eq!(broken(change), expected);
    };
    named(
        |r| {
            block_mut(r, 1).bound_to = Some(block_key(2));
            block_mut(r, 2).bound_to = Some(block_key(3));
            block_mut(r, 3).bound_to = Some(block_key(1));
            // Bound to the loop, but not in it.
            block_mut(r, 4).bound_to = Some(block_key(1));
        },
        &Rule::BoundLoop,
    );
    named(
        |r| {
            block_mut(r, 1).acts_for = acts_for(2);
            block_mut(r, 2).acts_for = acts_for(3);
            block_mut(r, 3).acts_for = acts_for(1);
            block_mut(r, 4).acts_for = acts_for(1);
        },
        &Rule::ActsForLoop,
    );
}

#[test]
fn a_block_that_only_leads_into_a_loop_is_not_in_it() {
    let all = broken(|r| {
        block_mut(r, 1).bound_to = Some(block_key(2));
        block_mut(r, 2).bound_to = Some(block_key(3));
        block_mut(r, 3).bound_to = Some(block_key(2));
    });
    let looped = |n| Broken {
        record: a_block(n),
        rule: Rule::BoundLoop,
    };
    assert_eq!(all, [looped(2), looped(3)]);
}

#[test]
fn a_loop_through_a_block_on_another_host_is_still_a_loop() {
    let all = broken(|r| {
        // 1 lives on the other host and is shown here.
        block_mut(r, 1).home = Home::On(FAR);
        block_mut(r, 1).acts_for = acts_for(4);
        let mut far = here(1);
        far.host = FAR;
        let who = party(Party::Block(far), Evidence::Relayed { by: FAR });
        block_mut(r, 4).acts_for = ActsFor::One(Box::new(who.into())).into();
    });
    let looped = |n| Broken {
        record: a_block(n),
        rule: Rule::ActsForLoop,
    };
    assert_eq!(all, [looped(1), looped(4)]);
}
