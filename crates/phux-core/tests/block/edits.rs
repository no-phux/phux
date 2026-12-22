//! Layout edits: each changes the spot or divider it names and nothing
//! else, unknown fields included.

use std::collections::BTreeMap;

use phux_core::block::{
    Axis, BlockKey, LayoutError, LayoutNode, MAX_LAYOUT_DEPTH, Share, Side, Stack, StackError,
    neighbors,
};
use proptest::prelude::*;
use proptest::sample::Index;

use crate::support::{block_key, column, layouts, leaf, row, share, stack};

const NEW: BlockKey = block_key(250);

#[derive(Debug, Clone, Copy)]
enum Edit {
    Beside(Side, Option<u16>),
    Edge(Side, Option<u16>),
    Stack,
    Without,
    Swap,
    Replace,
    Divider(u16),
    Front,
}

fn edit() -> impl Strategy<Value = Edit> {
    let side = || prop::sample::select(vec![Side::Left, Side::Right, Side::Above, Side::Below]);
    let part = || prop::option::of(1..Share::WHOLE);
    prop_oneof![
        (side(), part()).prop_map(|(side, part)| Edit::Beside(side, part)),
        (side(), part()).prop_map(|(side, part)| Edit::Edge(side, part)),
        Just(Edit::Stack),
        Just(Edit::Without),
        Just(Edit::Swap),
        Just(Edit::Replace),
        (1..Share::WHOLE).prop_map(Edit::Divider),
        Just(Edit::Front),
    ]
}

/// Every split by the unknown field only it has: its axis, share, and the
/// blocks before and after its divider.
type Splits = BTreeMap<u64, (Axis, Share, Vec<BlockKey>, Vec<BlockKey>)>;

fn splits(node: &LayoutNode<Stack>, out: &mut Splits) {
    if let LayoutNode::Split(split) = node {
        // A split this test's edit made has no mark.
        if let Some(id) = split.extra.get("later").and_then(serde_json::Value::as_u64) {
            let sides = [&split.first, &split.second].map(|side| side.blocks().collect());
            let [first, second] = sides;
            out.insert(id, (split.axis, split.share, first, second));
        }
        splits(&split.first, out);
        splits(&split.second, out);
    }
}

fn table(node: &LayoutNode<Stack>) -> Splits {
    let mut out = Splits::new();
    splits(node, &mut out);
    out
}

fn front_of(layout: &LayoutNode<Stack>, block: BlockKey) -> BlockKey {
    layout.stack_of(block).unwrap().default_front()
}

/// `layout` as text with each of `a` and `b` written where the other was.
fn renamed(layout: &LayoutNode<Stack>, a: BlockKey, b: BlockKey) -> String {
    let text = serde_json::to_string(layout).unwrap();
    text.replace(&a.to_string(), "?")
        .replace(&b.to_string(), &a.to_string())
        .replace('?', &b.to_string())
}

/// Apply `edit` to `a` (and `b`), and check the result against `before`.
fn check(before: &LayoutNode<Stack>, edit: Edit, a: BlockKey, b: BlockKey) {
    let mut after = before.clone();
    let part = |part: Option<u16>| part.map(share);
    match edit {
        Edit::Beside(side, part_of) => {
            after.insert_beside(NEW, a, side, part(part_of)).unwrap();
            let beside: Vec<_> = neighbors(&after, a, side).unwrap();
            assert_eq!(beside, [&Stack::from(NEW)], "it alone is on that side");
            check_added(before, &after, side, part(part_of), a);
        }
        Edit::Edge(side, part_of) => {
            after.insert_edge(NEW, side, part(part_of)).unwrap();
            for free in [Side::Left, Side::Right, Side::Above, Side::Below] {
                let touching = neighbors(&after, NEW, free).unwrap();
                assert_eq!(touching.is_empty(), free != side.opposite(), "{free:?}");
            }
            check_added(before, &after, side, part(part_of), a);
        }
        Edit::Stack => {
            after.stack_with(NEW, a).unwrap();
            assert_eq!(front_of(&after, a), front_of(before, a));
            let blocks = after.stack_of(NEW).unwrap().blocks();
            let at = blocks.iter().position(|block| *block == NEW).unwrap();
            assert_eq!(blocks[at - 1], a);
            assert_eq!(after.without(NEW).unwrap().as_ref(), Some(before));
        }
        Edit::Without => check_removed(before, a),
        Edit::Swap => {
            after.swap(a, b).unwrap();
            assert_eq!(
                serde_json::to_string(&after).unwrap(),
                renamed(before, a, b)
            );
        }
        Edit::Replace => {
            after.replace(a, NEW).unwrap();
            assert_eq!(
                serde_json::to_string(&after).unwrap(),
                renamed(before, a, NEW)
            );
        }
        Edit::Divider(to) => check_divider(before, a, b, share(to)),
        Edit::Front => {
            after.set_front(a).unwrap();
            assert_eq!(front_of(&after, a), a);
            after.set_front(front_of(before, a)).unwrap();
            assert_eq!(after, *before);
        }
    }
}

/// One new split holds the new block, and taking it out gives back exactly
/// what was there.
fn check_added(
    before: &LayoutNode<Stack>,
    after: &LayoutNode<Stack>,
    side: Side,
    part: Option<Share>,
    beside: BlockKey,
) {
    assert_eq!(after.without(NEW).unwrap().as_ref(), Some(before));
    // The new divider takes a new share, so it is the one between the two.
    let mut moved = after.clone();
    let divider = part.unwrap_or(Share::HALF);
    moved.set_divider(NEW, beside, divider).unwrap();
    assert_eq!(moved, *after, "the divider is where it was asked to be");
    let order: Vec<_> = after.blocks().collect();
    let place = |key| order.iter().position(|block| *block == key).unwrap();
    assert_eq!(place(NEW) < place(beside), side.is_first());
}

fn check_removed(before: &LayoutNode<Stack>, gone: BlockKey) {
    let Some(after) = before.without(gone).unwrap() else {
        assert_eq!(before.blocks().collect::<Vec<_>>(), [gone]);
        return;
    };
    assert!(before.blocks().filter(|b| *b != gone).eq(after.blocks()));
    let kept = |blocks: &Vec<BlockKey>| -> Vec<_> {
        blocks.iter().copied().filter(|b| *b != gone).collect()
    };
    let expected: Splits = table(before)
        .into_iter()
        .map(|(id, (axis, share, a, b))| (id, (axis, share, kept(&a), kept(&b))))
        .filter(|(_, (_, _, a, b))| !a.is_empty() && !b.is_empty())
        .collect();
    assert_eq!(table(&after), expected);
    for stack in before.leaves() {
        let Some(other) = stack.blocks().iter().find(|b| **b != gone) else {
            continue;
        };
        let now = after.stack_of(*other).unwrap();
        assert_eq!(now.extra(), stack.extra());
        if stack.default_front() != gone {
            assert_eq!(now.default_front(), stack.default_front());
        }
    }
}

fn check_divider(before: &LayoutNode<Stack>, a: BlockKey, b: BlockKey, to: Share) {
    let mut after = before.clone();
    let together = before.stack_of(a).unwrap().holds(b);
    let result = after.set_divider(a, b, to);
    if together {
        assert_eq!(result, Err(LayoutError::NoDivider(a, b)));
        assert_eq!(after, *before);
        return;
    }
    result.unwrap();
    let mut expected = table(before);
    let mut between = expected
        .values_mut()
        .filter(|(_, _, first, second)| {
            (first.contains(&a) && second.contains(&b))
                || (first.contains(&b) && second.contains(&a))
        })
        .collect::<Vec<_>>();
    assert_eq!(between.len(), 1);
    between[0].1 = to;
    assert_eq!(table(&after), expected);
    assert!(after.leaves().eq(&before.leaves()));
    let mut reversed = before.clone();
    reversed.set_divider(b, a, to).unwrap();
    assert_eq!(reversed, after);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn an_edit_changes_only_what_it_names(
        layout in layouts(),
        edit in edit(),
        a in any::<Index>(),
        b in any::<Index>(),
    ) {
        let blocks: Vec<_> = layout.blocks().collect();
        check(&layout, edit, *a.get(&blocks), *b.get(&blocks));
    }
}

#[test]
fn opening_beside_a_hidden_block_splits_its_whole_stack() {
    let mut layout = stack(&[1, 2], 0);
    layout
        .insert_beside(block_key(3), block_key(2), Side::Left, Some(share(3000)))
        .unwrap();
    assert_eq!(layout, row(3000, leaf(3), stack(&[1, 2], 0)));
}

#[test]
fn an_edge_is_a_full_side_of_the_tab() {
    let mut layout = row(5000, leaf(1), leaf(2));
    layout.insert_edge(block_key(3), Side::Below, None).unwrap();
    assert_eq!(layout, column(5000, row(5000, leaf(1), leaf(2)), leaf(3)));
}

#[test]
fn a_front_that_goes_is_followed_by_the_next_or_the_last() {
    let left = |blocks: &[u8], front, gone| stack(blocks, front).without(block_key(gone)).unwrap();
    assert_eq!(left(&[1, 2, 3], 1, 2), Some(stack(&[1, 3], 1)));
    assert_eq!(left(&[1, 2, 3], 2, 3), Some(stack(&[1, 2], 1)));
    assert_eq!(left(&[1, 2, 3], 2, 1), Some(stack(&[2, 3], 1)));
    assert_eq!(left(&[1], 0, 1), None);
}

#[test]
fn a_refused_edit_changes_nothing() {
    let before = row(4000, stack(&[1, 2], 1), leaf(3));
    let [one, two, three, gone] = [1, 2, 3, 9].map(block_key);
    let not_here = Err(LayoutError::NotHere(gone));
    let here = Err(LayoutError::AlreadyHere(three));
    let mut after = before.clone();
    let half = Share::HALF;
    assert_eq!(after.insert_beside(three, one, Side::Left, None), here);
    assert_eq!(after.insert_beside(NEW, gone, Side::Left, None), not_here);
    assert_eq!(after.insert_edge(three, Side::Left, None), here);
    assert_eq!(after.stack_with(three, one), here);
    assert_eq!(after.stack_with(NEW, gone), not_here);
    assert_eq!(after.swap(one, gone), not_here);
    assert_eq!(after.swap(gone, one), not_here);
    assert_eq!(after.replace(one, three), here);
    assert_eq!(after.replace(gone, NEW), not_here);
    assert_eq!(after.set_front(gone), not_here);
    assert_eq!(after.set_divider(one, gone, half), not_here);
    let none = Err(LayoutError::NoDivider(one, two));
    assert_eq!(after.set_divider(one, two, half), none);
    let itself = Err(LayoutError::NoDivider(one, one));
    assert_eq!(after.set_divider(one, one, half), itself);
    assert_eq!(after.without(gone).map(|_| ()), not_here);
    assert_eq!(after, before);
}

#[test]
fn a_tab_stops_nesting_at_the_limit() {
    let mut layout = leaf(1);
    for n in 2..=u8::try_from(MAX_LAYOUT_DEPTH).unwrap() {
        layout
            .insert_beside(block_key(n), block_key(n - 1), Side::Right, None)
            .unwrap();
    }
    let before = layout.clone();
    let last = block_key(u8::try_from(MAX_LAYOUT_DEPTH).unwrap());
    let refused = Err(LayoutError::TooDeep);
    assert_eq!(layout.insert_beside(NEW, last, Side::Below, None), refused);
    assert_eq!(layout.insert_edge(NEW, Side::Above, None), refused);
    assert_eq!(layout, before);
    layout
        .insert_beside(NEW, block_key(1), Side::Below, None)
        .unwrap();
}

#[test]
fn a_full_stack_takes_no_more() {
    let blocks: Vec<_> = (1..=u128::from(u16::MAX))
        .map(|n| BlockKey::from_bytes(n.to_be_bytes()))
        .collect();
    let first = blocks[0];
    let mut layout = LayoutNode::Leaf(Stack::new(blocks.clone(), 0).unwrap());
    let before = layout.clone();
    let full = Err(LayoutError::Stack(StackError::Full));
    assert_eq!(layout.stack_with(NEW, first), full);
    assert_eq!(layout, before);
    let more = [blocks, vec![NEW]].concat();
    assert_eq!(Stack::new(more, 0), Err(StackError::Full));
}
