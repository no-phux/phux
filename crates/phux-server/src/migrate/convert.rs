//! The conversion itself.

use std::collections::{BTreeMap, BTreeSet};

use bytes::Bytes;
use phux_core::block::{
    Alias, Attribution, Block, BlockKey, Detached, Evidence, External, Extra, Facts, FlavorRef,
    Home, LayoutNode, MAX_LAYOUT_DEPTH, MAX_OPTIONS_BYTES, Model, Opaque, Party, Payload, Rows,
    RunState, Stack, TabKey, Why,
};
use phux_core::{
    Actor, LaunchSpec, PrincipalId, Resource, ResourceKey, ResourceKind, Session, Stamp,
};

use super::Error;
use super::external::conversation_id;
use super::names::Names;
use super::old::{Old, Strange};
use super::report::{Counts, Note, Report};
use crate::legacy1::{block_key, give_tags, tab_key, take};
use crate::org_store::v1::Stored as _;
use crate::org_store::v2::Seed;

mod compare;
mod known;

/// The format of options that are a 1.x launch: its JSON, as 1.x stored it.
pub const LAUNCH: &str = "v1.launch/1";

/// The format of options that are a whole 1.x row, of a kind only a later 1.x
/// knows.
pub const ROW: &str = "v1.resource/1";

/// The sessions phux keeps running for the config, by name, each with the
/// whole command its pane would be started with now.
pub type Standing = BTreeMap<String, Vec<String>>;

/// What a 2.0 store starts with.
#[derive(Debug, Clone)]
pub struct Converted {
    /// For [`crate::org_store::v2::Store::create`].
    pub seed: Seed,
    /// What a person should know.
    pub report: Report,
}

/// Make 2.0 records of `old`. Those of `standing` are left out where phux
/// itself made all that is in them.
///
/// # Errors
///
/// [`Error::Rules`], which would be a fault here: every store a 1.x server
/// opens converts.
pub fn convert(old: &Old, standing: &Standing) -> Result<Converted, Error> {
    let mut rows = take(&old.org);
    // First, because what is left out below had a number too.
    let renumbered = known::number(old, &mut rows);
    // After the numbers are the ones people know: tags are stored by those.
    give_tags(&mut rows, &old.live.tags);
    let mut work = Work {
        old,
        names: Names::of(old, &rows),
        rows,
        report: Report {
            from: old.from.what.clone(),
            files: old.from.files.clone(),
            before: Counts::of(&old.org),
            requests: old.claimed.len(),
            ..Report::default()
        },
    };
    work.say_what_was_read(renumbered);
    work.leave_standing_out(standing);
    work.join_apps();
    work.flatten();
    work.know_strangers();
    work.name_conversations();
    work.attribute();
    let payloads = work.options();
    work.say_what_was_left();
    let Work { rows, report, .. } = work;
    let model = Model::load(rows).map_err(|broken| {
        let all: Vec<_> = broken.iter().map(ToString::to_string).collect();
        Error::Rules(all.join("; "))
    })?;
    let seed = Seed {
        payloads,
        claimed: old.claimed.clone(),
        journal_seq: old.journal_seq,
        migrated_from: Some(old.from.what.clone()),
        ..Seed::new(model.into_rows())
    };
    Ok(Converted { seed, report })
}

struct Work<'a> {
    old: &'a Old,
    /// What everything was called, for the report.
    names: Names,
    rows: Rows,
    report: Report,
}

pub(super) fn is_here(block: &Block) -> bool {
    block.home == Home::Here
}

impl Work<'_> {
    fn note(&mut self, note: impl IntoIterator<Item = Note>) {
        self.report.notes.extend(note);
    }

    fn block(&mut self, key: BlockKey) -> Option<&mut Block> {
        self.rows.blocks.iter_mut().find(|block| block.key == key)
    }

    /// 1.x's record of a block. None for one on another host.
    fn resource(&self, block: BlockKey) -> Option<&Resource> {
        let key = ResourceKey::from_bytes(*block.as_bytes());
        self.old.org.resource(&key)
    }

    /// Leave out what phux made for an entry in the config. It makes it again.
    fn leave_standing_out(&mut self, standing: &Standing) {
        let org = &self.old.org;
        let named = |session: &&Session| standing.contains_key(&session.name);
        for session in org.sessions().filter(named) {
            let mut inside = self.rows.blocks.iter().filter(|b| b.session == session.key);
            let made = |key: Option<BlockKey>| {
                let old = key.and_then(|key| self.resource(key));
                old.is_some_and(|old| is_standing(old, &standing[&session.name]))
            };
            // A block that ends with phux's own pane goes with it.
            let own = session.key != self.rows.intake
                && inside
                    .clone()
                    .all(|block| is_here(block) && made(block.bound_to.or(Some(block.key))));
            let is_empty = inside.clone().next().is_none();
            let blocks = self.names.blocks(inside.by_ref().map(|block| block.key));
            let at = self.names.session(session.key);
            if !own || is_empty {
                let session = at;
                self.note([Note::NotStanding { session, is_empty }]);
                continue;
            }
            self.rows.blocks.retain(|row| row.session != session.key);
            self.rows.tabs.retain(|row| row.session != session.key);
            self.rows.sessions.retain(|row| row.key != session.key);
            let session = at;
            self.note([Note::Standing { session, blocks }]);
        }
    }

    /// The picture and the tree of one app are one block in 2.0, under the
    /// key of the picture. Which belongs to which can be told only when a
    /// terminal has one of each.
    fn join_apps(&mut self) {
        let mut apps: BTreeMap<BlockKey, [Vec<BlockKey>; 2]> = BTreeMap::new();
        for block in &self.rows.blocks {
            let kind = self.resource(block.key).map(|old| old.kind);
            let part = match kind {
                Some(ResourceKind::PixelSurface) => 0,
                Some(ResourceKind::AccessibilityTree) => 1,
                _ => continue,
            };
            if let Some(parent) = block.bound_to {
                apps.entry(parent).or_default()[part].push(block.key);
            }
        }
        for [pictures, trees] in apps.into_values() {
            if let ([picture], [tree]) = (&pictures[..], &trees[..]) {
                self.join(*picture, *tree);
            }
        }
    }

    fn join(&mut self, picture: BlockKey, tree: BlockKey) {
        let joined = (self.names.block(tree)).zip(self.names.block(picture));
        self.note(
            joined
                .clone()
                .map(|(tree, block)| Note::PartOf { tree, block }),
        );
        let tabs = &self.rows.tabs;
        if tabs.iter().any(|tab| tab.layout.holds(picture)) {
            for tab in self.keep_in_tabs(|block| block != tree) {
                let tab = self.names.tab(tab);
                let block = joined.clone().map(|(_, block)| block);
                self.note(
                    tab.zip(block)
                        .map(|(tab, block)| Note::JoinedTab { tab, block }),
                );
            }
        } else if let Some(tab) = self.rows.tabs.iter_mut().find(|tab| tab.layout.holds(tree))
            && tab.layout.replace(tree, picture).is_ok()
            && let Some(block) = self.block(picture)
        {
            block.detached = None;
        }
        let name = self.block(tree).and_then(|tree| tree.name.take());
        if let Some(block) = self.block(picture) {
            block.name = block.name.take().or(name);
        }
        self.rows.blocks.retain(|block| block.key != tree);
    }

    /// Take blocks out of every tab, and each tab with nothing left, which it
    /// returns.
    fn keep_in_tabs(&mut self, keep: impl Fn(BlockKey) -> bool) -> BTreeSet<TabKey> {
        let mut gone = BTreeSet::new();
        self.rows
            .tabs
            .retain_mut(|tab| match tab.layout.retain(&keep) {
                Some(layout) => {
                    tab.layout = layout;
                    true
                }
                None => !gone.insert(tab.key),
            });
        for session in &mut self.rows.sessions {
            session.tabs.retain(|tab| !gone.contains(tab));
        }
        gone
    }

    /// 1.x refuses a tab with more levels than 2.0 allows, so only a damaged
    /// store has one.
    fn flatten(&mut self) {
        let mut notes = Vec::new();
        for tab in &mut self.rows.tabs {
            if tab.layout.depth() <= MAX_LAYOUT_DEPTH {
                continue;
            }
            let before: BTreeSet<_> = tab.blocks().collect();
            cut(&mut tab.layout, MAX_LAYOUT_DEPTH);
            let after: BTreeSet<_> = tab.blocks().collect();
            notes.push((
                tab.key,
                before.difference(&after).copied().collect::<Vec<_>>(),
            ));
        }
        for (tab, blocks) in notes {
            for block in &blocks {
                if let Some(block) = self.block(*block) {
                    let (why, since) = (Why::NotPlaced.into(), Stamp(0));
                    block.detached = Some(Detached { why, since }.into());
                }
            }
            let blocks = self.names.blocks(blocks);
            self.note(self.names.tab(tab).map(|tab| Note::TooDeep { tab, blocks }));
        }
    }

    fn say_what_was_left(&mut self) {
        let named = self.rows.tabs.iter().filter_map(|tab| tab.name.as_deref());
        let numbered = named.filter(|name| name.bytes().all(|b| b.is_ascii_digit()));
        self.report.numbered_tabs = numbered.count();
        let sessions = self.old.org.sessions();
        self.report.last_used = sessions.filter(|s| s.recent.is_some()).count();
        self.report.after = Counts::after(&self.rows);
    }
}

/// Whether phux itself made this pane for an entry that runs `command`. Its
/// own program may have moved since.
fn is_standing(old: &Resource, command: &[String]) -> bool {
    let Some(LaunchSpec::Terminal(launch)) = &old.launch else {
        return false;
    };
    let file = |path: &String| {
        std::path::Path::new(path)
            .file_name()
            .map(ToOwned::to_owned)
    };
    let same = match (launch.argv.split_first(), command.split_first()) {
        (Some((was, with)), Some((is, now))) => with == now && file(was) == file(is),
        _ => false,
    };
    same && old.provenance.created_by.principal == PrincipalId::System
}

/// Keep `levels` of a layout, and of what is deeper only the first spot.
fn cut(node: &mut LayoutNode<Stack>, levels: usize) {
    let LayoutNode::Split(split) = node else {
        return;
    };
    if levels > 1 {
        cut(&mut split.first, levels - 1);
        cut(&mut split.second, levels - 1);
        return;
    }
    let first = first_spot(&split.first).clone();
    *node = LayoutNode::Leaf(first);
}

fn first_spot(mut node: &LayoutNode<Stack>) -> &Stack {
    loop {
        match node {
            LayoutNode::Leaf(stack) => return stack,
            LayoutNode::Split(split) => node = &split.first,
        }
    }
}
