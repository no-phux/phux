//! Tabs cut as deep as 1.x lets anyone cut them, or an older one did, and
//! requests that change them there.

use phux_core::{
    Arrangement, ArrangementOwner, CreatePlacement, EntryRef, EntryTarget, Group, LaunchMode,
    LaunchSpec, LayoutNode, NewResource, Op, Org, SplitDir, TerminalLaunch,
};

use super::super::world::Dice;
use super::plain::Area;

/// Most levels a tab may have, the pane counted: the wire's limit.
pub(super) const DEEPEST: usize = 64;

type Tree = LayoutNode<EntryRef>;

/// Levels of what a person sees of a tab.
pub(super) fn levels<D>(area: &Area<D>) -> usize {
    match area {
        Area::Spot { .. } => 1,
        Area::Cut { first, second, .. } => 1 + levels(first).max(levels(second)),
    }
}

fn depth(tree: &Tree) -> usize {
    match tree {
        LayoutNode::Leaf(_) => 1,
        LayoutNode::Split { left, right, .. } => 1 + depth(left).max(depth(right)),
    }
}

fn id(dice: &mut Dice) -> Option<[u8; 16]> {
    let all: Vec<u8> = (0..=255).collect();
    let mut id = [0; 16];
    for byte in &mut id {
        *byte = dice.of(&all)?;
    }
    Some(id)
}

/// Whether a 1.x server would take this layout from anyone.
pub(super) fn is_taken(layout: &Arrangement) -> bool {
    let document = crate::org_wire::document(&layout.groups);
    document.validate_wire().is_ok()
}

/// Cut a tab again and again. What is put beside it is a remote entry, or a
/// pane that has a place already: those are dropped when it is read, and the
/// tab is less deep than it is written.
pub(super) fn deepen(group: &mut Group, dice: &mut Dice) -> Option<()> {
    let to = dice.of(&[62, 63, 64, 64, 64, 65, 80])?;
    let here = group.tree.leaves().into_iter().cloned();
    let here: Vec<EntryRef> = here.map(|slot| slot.alone()).collect();
    let repeats = dice.one_in(3);
    for n in depth(&group.tree)..to {
        let mut entry = if repeats && dice.one_in(2) {
            dice.of(&here)?
        } else {
            let id = u32::try_from(n).ok()?;
            let host = "attic".to_owned();
            EntryRef::new([0; 16], EntryTarget::Satellite { host, id })
        };
        entry.entry = id(dice)?;
        let new = Box::new(LayoutNode::Leaf(entry));
        let old = Box::new(group.tree.clone());
        let (left, right) = if dice.one_in(2) {
            (old, new)
        } else {
            (new, old)
        };
        group.tree = LayoutNode::Split {
            dir: dice.of(&[SplitDir::Horizontal, SplitDir::Vertical])?,
            ratio: dice.of(&[0.5, 0.25, 0.9])?,
            left,
            right,
        };
    }
    Some(())
}

/// The slot at the bottom of a tree.
fn bottom(tree: &Tree) -> &EntryRef {
    match tree {
        LayoutNode::Leaf(slot) => slot,
        LayoutNode::Split { left, right, .. } if depth(left) >= depth(right) => bottom(left),
        LayoutNode::Split { right, .. } => bottom(right),
    }
}

/// Something a person does in the deepest tab there is, if one is near the
/// limit: move a pane within it, or open one beside its deepest.
pub(super) fn edit(org: &Org, seed: u64) -> Option<Op> {
    let mut dice = Dice(seed);
    let layouts = org.arrangements().filter(|layout| {
        let mut groups = layout.groups.iter();
        groups.any(|group| depth(&group.tree) >= DEEPEST - 4)
    });
    let layout = dice.of(&layouts.collect::<Vec<_>>())?;
    let ArrangementOwner::Session(session) = layout.owner else {
        return None;
    };
    let mut groups = layout.groups.clone();
    let deep = groups.iter_mut().max_by_key(|group| depth(&group.tree))?;
    let low = bottom(&deep.tree).clone();
    if dice.one_in(3) {
        let resource = low.resource()?;
        let run = org.resource(&resource)?.activation.as_ref()?;
        let placement = CreatePlacement::Beside {
            entry: low.entry,
            resource,
            instance: run.instance,
            activation: run.id,
            dir: SplitDir::Vertical,
            ratio: 0.5,
        };
        let launch = LaunchSpec::Terminal(TerminalLaunch::default());
        return Some(Op::ResourceCreate {
            session: Some(session),
            resource: NewResource {
                kind: launch.kind(),
                name: None,
                launch: Some(launch),
                on_exit: phux_core::ExitPolicy::Remove,
                parent: None,
                launch_mode: LaunchMode::Immediate,
            },
            placement: Some(placement),
        });
    }
    // Out of its spot, and to one side of another: mostly of the deepest.
    let slots: Vec<EntryRef> = deep.tree.leaves().into_iter().cloned().collect();
    let moved = dice.of(&slots)?;
    let rest = phux_core::arrangement::collapse(deep.tree.clone(), &|slot| *slot == moved)?;
    let to = if dice.one_in(3) {
        dice.of(&rest.leaves())?.clone()
    } else {
        bottom(&rest).clone()
    };
    deep.tree = rest;
    deep.tree
        .split(&to, moved, SplitDir::Horizontal, 0.5)
        .ok()?;
    Some(Op::ArrangementReplace {
        owner: layout.owner,
        expected: layout.revision,
        groups,
        slot_tabs: true,
    })
}
