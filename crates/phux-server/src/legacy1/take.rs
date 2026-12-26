//! Reads 1.x records as a 2.0 model. Pure, and the same every time.
//!
//! 1.x allows some things the model has no place for. Each has one rule here,
//! and the 1.x record stays as it is:
//!
//! - A pane in two spots is in the first, in the order the tabs are shown.
//! - A child in another session than its parent is in its parent's, in no
//!   tab. An ephemeral session this leaves with nothing is left out.
//! - A child whose parent is gone is bound to nothing and needs nothing.
//! - A tab with nothing left to show is left out.
//! - Control characters in a name are dropped, and a name with nothing left
//!   is no name. A session must have one, unlike any other: one that had to
//!   be changed gets the session's key added.
//! - Run zero is the first.

#[cfg(feature = "line2")]
use std::collections::BTreeMap;
use std::collections::BTreeSet;

use phux_core::block::{
    ActsFor, Alias, Block, BlockKey, BlockRef, CreatorName, Detached, EndsWith, Extra, Facts,
    FlavorRef, Home, Kept, OnEnd, Reach, Rows, RunId, Session, Tab, TabKey, Why,
};
use phux_core::{
    ActivationId, ExitPolicy, LaunchSpec, Org, Resource, ResourceKey, ResourceKind, SessionKey,
    SessionLifetime, Stamp,
};
use sha2::{Digest, Sha256};

use super::given::unknown;

mod layout;
mod run;

pub(super) use layout::{Layout, share};
pub(super) use run::outcome;

/// Every 1.x kind.
pub(super) const KINDS: [ResourceKind; 6] = [
    ResourceKind::Terminal,
    ResourceKind::AgentSession,
    ResourceKind::AccessibilityTree,
    ResourceKind::PixelSurface,
    ResourceKind::Document,
    ResourceKind::Process,
];

/// The whole model the 1.x records describe.
pub(crate) fn take(org: &Org) -> Rows {
    let read = Reader { org };
    let mut rows = Rows {
        host: org.authority().id,
        intake: org.authority().intake_session(),
        next_alias: Alias(1),
        sessions: Vec::new(),
        tabs: Vec::new(),
        blocks: Vec::new(),
        closes: Vec::new(),
        owed: Vec::new(),
        stops: Vec::new(),
        externals: Vec::new(),
        receipts: Vec::new(),
    };
    let mut placed = BTreeSet::new();
    for old in org.sessions() {
        let layout = read.layout(old.key);
        placed.extend(layout.tabs.iter().flat_map(Tab::blocks));
        rows.sessions.extend(read.session(old.key, &layout.tabs));
        rows.blocks
            .extend(layout.remote.iter().map(|entry| entry.block(old.key)));
        rows.tabs.extend(layout.tabs);
    }
    let here = org.resources().map(|old| read.block(old));
    rows.blocks.extend(here);
    for (block, number) in rows.blocks.iter_mut().zip(1..) {
        block.alias = Alias(number);
        rows.next_alias = Alias(number + 1);
        if placed.contains(&block.key) {
            block.detached = None;
        }
    }
    rows
}

/// Answers how one 1.x record reads, looking at no more than it has to.
#[derive(Clone, Copy)]
pub(super) struct Reader<'a> {
    pub(super) org: &'a Org,
}

impl Reader<'_> {
    /// The session a block is in: a child is where its parent is.
    pub(super) fn session_of(self, old: &Resource) -> SessionKey {
        let parent = self
            .org
            .bound_to(old)
            .and_then(|key| self.org.resource(&key));
        parent.map_or(old.session, |parent| parent.session)
    }

    pub(super) fn is_in(self, key: ResourceKey, session: SessionKey) -> bool {
        let old = self.org.resource(&key);
        old.is_some_and(|old| self.session_of(old) == session)
    }

    pub(super) fn facts(self, old: &Resource) -> Facts {
        Facts {
            needs_binding: self.org.bound_to(old).is_some(),
            ..facts(old.kind)
        }
    }

    /// A block, in no tab.
    pub(super) fn block(self, old: &Resource) -> Block {
        let parent = old.provenance.parent;
        let runs_in = parent.filter(|_| old.kind == ResourceKind::AgentSession);
        Block {
            key: block_key(old.key),
            alias: Alias(0),
            session: self.session_of(old),
            home: Home::Here,
            borrowed: false,
            facts: self.facts(old).into(),
            made_by: made_by(old),
            name: old.name.as_deref().and_then(name),
            tags: BTreeSet::new(),
            detached: Some(detached(why(old.kind))),
            bound_to: self.org.bound_to(old).map(block_key),
            runs_in: runs_in.map(|key| BlockRef {
                host: self.org.authority().id,
                block: block_key(key),
            }),
            started_by: unknown().into(),
            chosen: Kept::default(),
            acts_for: ActsFor::Unknown.into(),
            reach: Reach::Granted,
            created: old.activation.as_ref().map_or(Stamp(0), |a| a.started),
            on_end: on_end(old.on_exit),
            run: old.activation.as_ref().map(|a| run::run(a).into()),
            external: None,
            needs: BTreeSet::new(),
            revision: old.revision,
            extra: Extra::new(),
        }
    }

    /// A session with these tabs, unless it is one the model has no place
    /// for.
    pub(super) fn session(self, key: SessionKey, tabs: &[Tab]) -> Option<Session> {
        let old = self.org.session(&key).filter(|_| self.holds(key))?;
        Some(Session {
            key,
            name: session_name(key, &old.name),
            lifetime: old.lifetime,
            awaiting: old.awaiting_organization,
            place: None,
            tabs: tabs.iter().map(|tab| tab.key).collect(),
            view: 0,
            attrs: old.attrs.clone().into(),
            created: old.created,
            needs: BTreeSet::new(),
            revision: old.revision,
            extra: Extra::new(),
        })
    }

    /// Whether the model has this session.
    pub(super) fn holds(self, key: SessionKey) -> bool {
        self.org.session(&key).is_some_and(|old| {
            old.lifetime == SessionLifetime::Persistent
                || old.members.iter().any(|member| self.is_in(*member, key))
                || self.has_remote(old)
        })
    }
}

/// The key of a tab. Always worked out from both ids, because 1.x lets the
/// groups of two sessions share one and the model never does. So it depends on
/// nothing else, and is the same after every start.
pub(crate) fn tab_key(session: SessionKey, group: [u8; 16]) -> TabKey {
    TabKey::from_bytes(derived("tab", &[session.as_bytes(), &group]))
}

/// The number of a run. 1.x never gives out zero, but reads a record with it.
pub(super) fn run_id(old: ActivationId) -> RunId {
    RunId(old.get()).max(RunId::FIRST)
}

/// Sixteen bytes worked out from others, the same every time.
pub(super) fn derived(what: &str, from: &[&[u8]]) -> [u8; 16] {
    let mut hash = Sha256::new();
    hash.update(b"phux 1.x ");
    hash.update(what.as_bytes());
    for part in from {
        hash.update([0]);
        hash.update(part);
    }
    let digest = hash.finalize();
    std::array::from_fn(|at| digest[at])
}

pub(crate) const fn block_key(key: ResourceKey) -> BlockKey {
    BlockKey::from_bytes(*key.as_bytes())
}

pub(super) const fn on_end(policy: ExitPolicy) -> OnEnd {
    match policy {
        ExitPolicy::Remove => OnEnd::Remove,
        ExitPolicy::Retain => OnEnd::Keep,
    }
}

/// Why a block that is in no tab is not.
pub(super) const fn why(kind: ResourceKind) -> Why {
    match kind {
        ResourceKind::Process => Why::NoView,
        _ => Why::NotPlaced,
    }
}

fn detached(why: Why) -> Kept<Detached> {
    let since = Stamp(0);
    Detached {
        why: why.into(),
        since,
    }
    .into()
}

/// What 1.x lets any block of a kind do. What an app allows beyond that it
/// checks itself, before 1.x is asked.
const fn facts(kind: ResourceKind) -> Facts {
    let runs_here = matches!(kind, ResourceKind::Terminal | ResourceKind::Process);
    Facts {
        placeable: !matches!(kind, ResourceKind::Process),
        needs_binding: kind.requires_parent(),
        can_be_bound_to: kind.can_parent(),
        can_run_again: true,
        controllable: matches!(kind, ResourceKind::Terminal),
        ends_with: if runs_here {
            EndsWith::Server
        } else {
            EndsWith::Creator
        },
        holds_server: true,
        // Told things and asking, wherever it runs.
        converses: matches!(kind, ResourceKind::AgentSession),
    }
}

/// What made a block: the creator that takes over its kind.
fn made_by(old: &Resource) -> Kept<FlavorRef> {
    let runs_something =
        matches!(&old.launch, Some(LaunchSpec::Terminal(launch)) if !launch.argv.is_empty());
    let flavor = match old.kind {
        ResourceKind::Terminal if runs_something => "command",
        ResourceKind::Terminal => "shell",
        ResourceKind::AgentSession => "conversation",
        ResourceKind::AccessibilityTree => "tree",
        ResourceKind::PixelSurface => "picture",
        ResourceKind::Document => "document",
        ResourceKind::Process => "command",
    };
    flavor_of(old.kind, flavor).into()
}

fn flavor_of(kind: ResourceKind, flavor: &str) -> FlavorRef {
    FlavorRef {
        creator: creator(kind),
        flavor: flavor
            .parse()
            .unwrap_or_else(|_| unreachable!("a fixed name")),
        from: None,
        base: None,
    }
}

/// The creator that takes over a kind.
pub(super) fn creator(kind: ResourceKind) -> CreatorName {
    let name = match kind {
        ResourceKind::Terminal => "phux.terminal",
        ResourceKind::AgentSession => "phux.agent",
        ResourceKind::AccessibilityTree | ResourceKind::PixelSurface => "phux.app",
        ResourceKind::Document => "phux.file",
        ResourceKind::Process => "phux.job",
    };
    name.parse()
        .unwrap_or_else(|_| unreachable!("a fixed name"))
}

/// A name the model accepts, or none.
pub(super) fn name(old: &str) -> Option<String> {
    let mut name: String = old.chars().filter(|c| !c.is_control()).collect();
    name.truncate(name.floor_char_boundary(phux_core::session::MAX_NAME_BYTES));
    (!name.trim().is_empty()).then_some(name)
}

/// Put a pane's 1.x tags on the block that kept its number. A value that is
/// not the JSON array 1.x stores, or a name that is not a tag, is left out.
#[cfg(feature = "line2")]
pub(crate) fn give_tags(rows: &mut Rows, tags: &BTreeMap<u32, Vec<u8>>) {
    if tags.is_empty() {
        return;
    }
    for block in &mut rows.blocks {
        let Some(bytes) = tags.get(&block.alias.0) else {
            continue;
        };
        block.tags = read_tags(bytes);
    }
}

#[cfg(feature = "line2")]
fn read_tags(bytes: &[u8]) -> BTreeSet<phux_core::block::TagName> {
    let Ok(names) = serde_json::from_slice::<Vec<String>>(bytes) else {
        return BTreeSet::new();
    };
    names
        .into_iter()
        .filter_map(|text| phux_core::block::TagName::new(text).ok())
        .collect()
}

fn session_name(key: SessionKey, old: &str) -> String {
    match name(old) {
        Some(name) if name == old => name,
        changed => {
            let mut name = changed.unwrap_or_else(|| "unnamed".to_owned());
            let key = format!(" {key}");
            let room = phux_core::session::MAX_NAME_BYTES - key.len();
            name.truncate(name.floor_char_boundary(room));
            name + &key
        }
    }
}
