//! Writes 1.x records from the model, for a change that starts there: the
//! other direction of [`super::take`].
//!
//! A close is such a change. Its block keeps its spot in the model until the
//! close lands, so an undo has nothing to put back, and a 1.x client sees the
//! layout without it. So what is written is the layout as it is drawn.
//!
//! Only what the change touches is written anew. The rest stays as 1.x has it
//! to the last bit: the ids of tabs and entries, dividers finer than a share
//! can say, and names with characters the model drops.

use std::collections::BTreeMap;

use phux_core::arrangement::collapse;
use phux_core::block::{Axis, BlockKey, LayoutNode, Model, Share, Stack, Tab};
use phux_core::{EntryRef, Group, SessionKey, SplitDir};

use super::take::{Reader, entry_key, group_name, share, tab_key};

/// The 1.x layout of `session` as the model draws it.
///
/// `known` are 1.x layouts of the session that together have every tab and
/// entry the model draws: first the one it has now, then those from before
/// each close that still waits. A tab that is closing whole is in none but
/// those.
///
/// 1.x may show what the model has no place for, such as a child whose parent
/// is in another session. That stays where it is.
///
/// `None` when `known` lacks something, or when 1.x could not say what the
/// model has. Nothing is made up or dropped then, and the caller does without
/// the model.
pub(super) fn groups(
    model: &Model,
    read: Reader<'_>,
    session: SessionKey,
    known: &[&[Group]],
) -> Option<Vec<Group>> {
    let row = model.session(session)?;
    let tabs = row.tabs.iter().filter_map(|key| model.tab(*key));
    let drawn = tabs.filter_map(|tab| {
        let layout = model.drawn(tab.key)?;
        Some(Tab {
            layout,
            ..tab.clone()
        })
    });
    let drawn: Vec<_> = drawn.collect();
    let closing = |entry: &EntryRef| model.is_closing(entry_key(session, entry));
    let open = |groups: &&[Group]| -> Vec<Group> {
        let open = |group| without(group, &closing);
        groups.iter().filter_map(open).collect()
    };
    let known: Vec<_> = known.iter().map(open).collect();
    // Mostly a close changes nothing else.
    let now = known.first()?;
    let layout = read.layout_of(session, now);
    if same(&layout.tabs, &drawn) {
        return Some(now.clone());
    }
    let writer = Writer::new(read, session, &known);
    let mut groups: Vec<_> = drawn
        .iter()
        .map(|tab| writer.group(tab))
        .collect::<Option<_>>()?;
    let extra = |entry: &EntryRef| layout.left_out.contains(&entry.entry);
    keep(&mut groups, now, &extra);
    let kept = entries(now).filter(|entry| extra(entry));
    let all_kept = kept
        .into_iter()
        .all(|kept| entries(&groups).any(|is| is.entry == kept.entry));
    let says = same(&read.layout_of(session, &groups).tabs, &drawn);
    (all_kept && says).then_some(groups)
}

/// Every entry in some groups, those behind others too.
fn entries(groups: &[Group]) -> impl Iterator<Item = &EntryRef> {
    let slots = groups.iter().flat_map(|group| group.tree.leaves());
    slots.flat_map(EntryRef::slot_entries)
}

/// A group without the entries `gone` names. `None` when none is left.
fn without(group: &Group, gone: &impl Fn(&EntryRef) -> bool) -> Option<Group> {
    if !entries(std::slice::from_ref(group)).any(gone) {
        return Some(group.clone());
    }
    let tree = group.tree.map(&mut |slot: &EntryRef| {
        let (strip, shown) = slot.strip();
        // Losing its front, a stack shows the next one.
        let before = strip[..shown].iter().filter(|entry| !gone(entry)).count();
        let left: Vec<_> = strip.into_iter().filter(|entry| !gone(entry)).collect();
        let shown = before.min(left.len().saturating_sub(1));
        EntryRef::from_strip(left, shown)
    });
    let tree = collapse(tree, &Option::is_none)?;
    let tree = tree.try_map(&mut |slot: &Option<EntryRef>| slot.clone().ok_or(()));
    Some(Group {
        tree: tree.ok()?,
        ..group.clone()
    })
}

/// Put back the groups of `now` with nothing in them but `extra` entries, each
/// behind the one it was behind.
fn keep(groups: &mut Vec<Group>, now: &[Group], extra: &impl Fn(&EntryRef) -> bool) {
    let mut at = 0;
    for group in now {
        if let Some(is) = groups.iter().position(|is| is.id == group.id) {
            at = is + 1;
        } else if entries(std::slice::from_ref(group)).all(extra) {
            groups.insert(at, group.clone());
            at += 1;
        }
    }
}

/// Whether two lists of tabs draw the same. Revisions, and fields only one
/// side knows, say nothing about that.
fn same(a: &[Tab], b: &[Tab]) -> bool {
    let said = |tab: &Tab| (tab.key, tab.name.clone(), tab.locked);
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(a, b)| said(a) == said(b) && a.layout == b.layout)
}

struct Writer<'a> {
    session: SessionKey,
    /// Every version of every tab, the newest first, and what the model makes
    /// of it. Whole layouts are read: a pane listed twice is in its first tab.
    versions: Vec<(&'a Group, Option<LayoutNode<Stack>>)>,
    /// How 1.x names each block, in the newest layout that has it.
    names: BTreeMap<BlockKey, EntryRef>,
}

impl<'a> Writer<'a> {
    fn new(read: Reader<'_>, session: SessionKey, known: &'a [Vec<Group>]) -> Self {
        let mut names = BTreeMap::new();
        for entry in known.iter().flat_map(|groups| entries(groups)) {
            let key = entry_key(session, entry);
            names.entry(key).or_insert_with(|| entry.alone());
        }
        let versions = known.iter().flat_map(|groups| {
            let mut tabs = read.layout_of(session, groups).tabs;
            groups.iter().map(move |group| {
                let key = tab_key(session, group.id);
                let at = tabs.iter().position(|tab| tab.key == key);
                (group, at.map(|at| tabs.swap_remove(at).layout))
            })
        });
        Self {
            session,
            versions: versions.collect(),
            names,
        }
    }

    fn group(&self, tab: &Tab) -> Option<Group> {
        let versions = self.versions.iter();
        let versions: Vec<_> = versions
            .filter(|(group, _)| tab_key(self.session, group.id) == tab.key)
            .collect();
        let (newest, _) = versions.first()?;
        let same = versions
            .iter()
            .find(|(_, layout)| layout.as_ref() == Some(&tab.layout));
        let tree = match same {
            Some((same, _)) => same.tree.clone(),
            None => self.node(
                &tab.layout,
                &dividers(versions.iter().map(|(group, _)| *group)),
            )?,
        };
        let name = group_name(newest);
        Some(Group {
            id: newest.id,
            name: if name == tab.name {
                newest.name.clone()
            } else {
                tab.name.clone()
            },
            tree,
            locked: tab.locked,
        })
    }

    fn node(
        &self,
        node: &LayoutNode<Stack>,
        dividers: &[f32],
    ) -> Option<phux_core::LayoutNode<EntryRef>> {
        Some(match node {
            LayoutNode::Leaf(stack) => phux_core::LayoutNode::Leaf(self.slot(stack)?),
            LayoutNode::Split(split) => phux_core::LayoutNode::Split {
                dir: match split.axis {
                    Axis::Row => SplitDir::Horizontal,
                    Axis::Column => SplitDir::Vertical,
                },
                ratio: ratio(split.share, dividers),
                left: Box::new(self.node(&split.first, dividers)?),
                right: Box::new(self.node(&split.second, dividers)?),
            },
        })
    }

    fn slot(&self, stack: &Stack) -> Option<EntryRef> {
        let blocks = stack.blocks();
        let strip = blocks.iter().map(|block| self.names.get(block).cloned());
        let front = stack.default_front();
        let shown = blocks.iter().position(|block| *block == front)?;
        EntryRef::from_strip(strip.collect::<Option<_>>()?, shown)
    }
}

/// Every divider in some 1.x versions of a tab, the newest first.
fn dividers<'a>(versions: impl Iterator<Item = &'a Group>) -> Vec<f32> {
    let mut all = Vec::new();
    for group in versions {
        let mut tree = group.tree.clone();
        tree.for_each_ratio_mut(&mut |ratio| all.push(*ratio));
    }
    all
}

/// A share as 1.x says it: exactly as it said it before, if it did.
fn ratio(of: Share, dividers: &[f32]) -> f32 {
    let said = dividers.iter().copied().find(|ratio| share(*ratio) == of);
    said.unwrap_or_else(|| f32::from(of.get()) / f32::from(Share::WHOLE))
}
