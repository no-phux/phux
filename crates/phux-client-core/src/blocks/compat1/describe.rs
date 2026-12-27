//! 1.x records as blocks and sessions, by the same rules as `legacy1` in the
//! server. What the wire does not say stays empty: when anything was made,
//! who made it, and what command a terminal runs.

use std::collections::BTreeSet;

use phux_core::block::{
    ActsFor, Alias, Block, BlockKey, BlockRef, CreatorGeneration, Detached, EndsWith, Extra, Facts,
    FlavorRef, Home, HostKey, Kept, OnEnd, Open, Outcome, Reach, Run, RunId, RunState, Session,
    TabKey, Why,
};
use phux_core::project_identity::SessionProject;
use phux_core::session::MAX_NAME_BYTES;
use phux_core::{Attrs, Revision, SessionKey, SessionLifetime, Stamp};
use phux_protocol::api::LaunchStage;
use phux_protocol::ids::{ResourceId, ResourceKind};
use phux_protocol::wire::frame::{
    ActivationInfo, EntryRef, EntryTarget, ExecState, ExitPolicy, Outcome as Ended, ResourceRecord,
    SessionLifetime as Lifetime, SessionRecord,
};

use super::facts::unknown;
use super::keys::{block_key, instance, revision, session_key};

/// 1.x never says when.
const NO_TIME: Stamp = Stamp(0);

/// A block, in no tab. `parent` is what it was started in, if that is here.
pub(super) fn block(
    old: &ResourceRecord,
    session: SessionKey,
    parent: Option<BlockKey>,
    host: HostKey,
) -> Block {
    let kind = old.kind;
    let bound_to = parent.filter(|_| kind != ResourceKind::Terminal);
    let runs_in = parent.filter(|_| kind == ResourceKind::AgentSession);
    let why = match kind {
        ResourceKind::Process => Why::NoView,
        _ => Why::NotPlaced,
    };
    Block {
        key: block_key(old.key),
        alias: Alias(number(old).unwrap_or(0)),
        session,
        home: Home::Here,
        borrowed: false,
        facts: Facts {
            needs_binding: bound_to.is_some(),
            ..facts(kind)
        }
        .into(),
        made_by: made_by(kind).into(),
        name: old.name.as_deref().and_then(name),
        tags: BTreeSet::new(),
        notices: Open::default(),
        detached: Some(detached(why)),
        bound_to,
        runs_in: runs_in.map(|block| BlockRef { host, block }),
        started_by: unknown().into(),
        chosen: Kept::default(),
        acts_for: ActsFor::Unknown.into(),
        reach: Reach::Granted,
        created: NO_TIME,
        on_end: match old.on_exit {
            ExitPolicy::Remove => OnEnd::Remove,
            _ => OnEnd::Keep,
        },
        run: old.activation.as_ref().map(|run| self::run(run).into()),
        external: None,
        needs: BTreeSet::new(),
        revision: revision(old.revision),
        extra: Extra::new(),
    }
}

/// What a 1.x layout shows from another host. All it knows is where.
pub(super) fn remote(key: BlockKey, session: SessionKey, entry: &EntryRef) -> Option<Block> {
    let EntryTarget::Satellite { host, id } = &entry.target else {
        return None;
    };
    Some(Block {
        key,
        alias: Alias(0),
        session,
        home: Home::Unmatched {
            host_name: host.as_str().to_owned(),
            old_id: *id,
        },
        borrowed: true,
        facts: Facts::UNSEEN.into(),
        made_by: made_by(ResourceKind::Terminal).into(),
        name: None,
        tags: BTreeSet::new(),
        notices: Open::default(),
        detached: None,
        bound_to: None,
        runs_in: None,
        started_by: unknown().into(),
        chosen: Kept::default(),
        acts_for: ActsFor::Unknown.into(),
        reach: Reach::Granted,
        created: NO_TIME,
        on_end: OnEnd::Keep,
        run: None,
        external: None,
        needs: BTreeSet::new(),
        revision: Revision::FIRST,
        extra: Extra::new(),
    })
}

/// A session with these tabs.
pub(super) fn session(old: &SessionRecord, tabs: Vec<TabKey>) -> Session {
    let key = session_key(old.key);
    Session {
        key,
        name: session_name(key, &old.name),
        lifetime: match old.lifetime {
            Lifetime::Ephemeral => SessionLifetime::Ephemeral,
            _ => SessionLifetime::Persistent,
        },
        awaiting: old.awaiting_organization,
        place: None,
        tabs,
        view: 0,
        attrs: attrs(&old.attrs).into(),
        created: NO_TIME,
        needs: BTreeSet::new(),
        revision: revision(old.revision),
        extra: Extra::new(),
    }
}

/// The number people know a pane by.
fn number(old: &ResourceRecord) -> Option<u32> {
    match old.live.as_ref().or(old.finished.as_ref())? {
        ResourceId::Local { id } => Some(*id),
        ResourceId::Satellite { .. } => None,
    }
}

fn detached(why: Why) -> Kept<Detached> {
    Detached {
        why: why.into(),
        since: NO_TIME,
    }
    .into()
}

/// What 1.x lets a block of a kind do.
const fn facts(kind: ResourceKind) -> Facts {
    let runs_here = matches!(kind, ResourceKind::Terminal | ResourceKind::Process);
    let known = !matches!(kind, ResourceKind::Unknown { .. });
    Facts {
        placeable: !matches!(kind, ResourceKind::Process),
        needs_binding: false,
        can_be_bound_to: matches!(kind, ResourceKind::Terminal),
        can_run_again: known,
        controllable: matches!(kind, ResourceKind::Terminal),
        ends_with: if runs_here {
            EndsWith::Server
        } else {
            EndsWith::Creator
        },
        holds_server: true,
        converses: matches!(kind, ResourceKind::AgentSession),
    }
}

/// The creator that takes over a kind, and the flavor it has there.
fn made_by(kind: ResourceKind) -> FlavorRef {
    let (creator, flavor) = match kind {
        ResourceKind::Terminal => ("phux.terminal", "shell"),
        ResourceKind::AgentSession => ("phux.agent", "conversation"),
        ResourceKind::AccessibilityTree => ("phux.app", "tree"),
        ResourceKind::PixelSurface => ("phux.app", "picture"),
        ResourceKind::Document => ("phux.file", "document"),
        ResourceKind::Process => ("phux.job", "command"),
        _ => ("unknown.v1", "block"),
    };
    FlavorRef {
        creator: creator
            .parse()
            .unwrap_or_else(|_| unreachable!("a fixed name")),
        flavor: flavor
            .parse()
            .unwrap_or_else(|_| unreachable!("a fixed name")),
        from: None,
        base: None,
    }
}

fn run(old: &ActivationInfo) -> Run {
    let outcome = outcome(old);
    Run {
        id: RunId(old.id.get()).max(RunId::FIRST),
        server: instance(old.instance),
        generation: CreatorGeneration::ZERO,
        state: match old.state {
            ExecState::Starting => RunState::Starting,
            ExecState::Running => RunState::Running,
            ExecState::Stopping => RunState::Stopping,
            ExecState::Completed | ExecState::Abandoned => RunState::Ended,
            ExecState::Failed => RunState::Failed,
            // With one from a newer server nobody can say either.
            ExecState::Lost | ExecState::Unknown(_) => RunState::Lost,
        },
        started: NO_TIME,
        ended: outcome.is_some().then_some(NO_TIME),
        outcome: outcome.map(Into::into),
        proc: None,
        // 1.x does not say how a run was asked to stop, nor why
        // one never started.
        stop: None,
        why: None,
    }
}

/// How a run ended, if it is over.
pub(super) fn outcome(old: &ActivationInfo) -> Option<Outcome> {
    Some(match old.state {
        ExecState::Starting
        | ExecState::Running
        | ExecState::Stopping
        | ExecState::Lost
        | ExecState::Unknown(_) => return None,
        ExecState::Abandoned => Outcome::Unobserved,
        ExecState::Failed => Outcome::NotStarted {
            stage: stage(old).to_owned(),
            errno: old.diagnostic.and_then(|diagnostic| diagnostic.errno),
        },
        ExecState::Completed => match old.outcome {
            Some(Ended::Exited(code)) => Outcome::Exited { code },
            Some(Ended::Signaled(signal)) => Outcome::Signaled { signal },
            _ => Outcome::Unobserved,
        },
    })
}

fn stage(old: &ActivationInfo) -> &'static str {
    match old.diagnostic.map(|diagnostic| diagnostic.stage) {
        Some(LaunchStage::Pty) => "pty",
        Some(LaunchStage::Spawn) => "spawn",
        Some(LaunchStage::Cwd) => "cwd",
        Some(LaunchStage::Exec) => "exec",
        Some(LaunchStage::Handshake) => "handshake",
        Some(LaunchStage::Engine) => "engine",
        None if old.launch_interrupted => "interrupted",
        _ => "unknown",
    }
}

fn attrs(pairs: &[(String, String)]) -> Attrs {
    let get = |wanted: &str| {
        let mut pairs = pairs.iter();
        pairs
            .find(|(name, _)| name == wanted)
            .map(|(_, value)| value.clone())
    };
    let borrowed = pairs.iter().map(|(n, v)| (n.as_str(), v.as_str()));
    Attrs {
        project: get("project"),
        directory: get("directory").map(Into::into),
        host_label: get("host"),
        repository: SessionProject::from_attrs(borrowed).map(Box::new),
        mission_task: get("mission.task"),
        project_link: get("project.link"),
    }
}

/// A name a block, tab or session can have, or none.
pub(super) fn name(old: &str) -> Option<String> {
    let mut name: String = old.chars().filter(|c| !c.is_control()).collect();
    name.truncate(name.floor_char_boundary(MAX_NAME_BYTES));
    (!name.trim().is_empty()).then_some(name)
}

/// A session must have one: one that had to be changed gets its key added.
fn session_name(key: SessionKey, old: &str) -> String {
    match name(old) {
        Some(name) if name == old => name,
        changed => {
            let mut name = changed.unwrap_or_else(|| "unnamed".to_owned());
            let key = format!(" {key}");
            name.truncate(name.floor_char_boundary(MAX_NAME_BYTES - key.len()));
            name + &key
        }
    }
}
