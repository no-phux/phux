//! 1.x values as the wire has them.

use phux_core as core;
use phux_core::Key16 as _;
use phux_protocol::ids as wire;
use phux_protocol::wire::frame;

pub fn entry(old: &core::EntryRef) -> frame::EntryRef {
    let target = match &old.target {
        core::EntryTarget::Member(key) => frame::EntryTarget::Member(resource(*key)),
        core::EntryTarget::Satellite { host, id } => frame::EntryTarget::Satellite {
            host: wire::SatelliteHost::new(host.clone()),
            id: *id,
        },
    };
    let mut new = frame::EntryRef::new(old.entry, target);
    new.tabs = old.tabs.iter().map(entry).collect();
    new.shown_at = old.shown_at;
    new
}

fn core_entry(old: &frame::EntryRef) -> core::EntryRef {
    let target = match &old.target {
        frame::EntryTarget::Member(key) => {
            core::EntryTarget::Member(core::ResourceKey::from_bytes(*key.as_bytes()))
        }
        frame::EntryTarget::Satellite { host, id } => core::EntryTarget::Satellite {
            host: host.as_str().to_owned(),
            id: *id,
        },
        _ => panic!("not a target 1.x knows"),
    };
    let mut new = core::EntryRef::new(old.entry, target);
    new.tabs = old.tabs.iter().map(core_entry).collect();
    new.shown_at = old.shown_at;
    new
}

fn node(old: &core::LayoutNode<core::EntryRef>) -> frame::ArrangementNode {
    match old {
        core::LayoutNode::Leaf(leaf) => frame::ArrangementNode::Leaf(entry(leaf)),
        core::LayoutNode::Split {
            dir,
            ratio,
            left,
            right,
        } => frame::ArrangementNode::Split {
            dir: match dir {
                core::SplitDir::Horizontal => frame::SplitDirection::Horizontal,
                core::SplitDir::Vertical => frame::SplitDirection::Vertical,
            },
            ratio: *ratio,
            first: Box::new(node(left)),
            second: Box::new(node(right)),
        },
    }
}

fn core_node(old: &frame::ArrangementNode) -> core::LayoutNode<core::EntryRef> {
    match old {
        frame::ArrangementNode::Leaf(leaf) => core::LayoutNode::Leaf(core_entry(leaf)),
        frame::ArrangementNode::Split {
            dir,
            ratio,
            first,
            second,
        } => core::LayoutNode::Split {
            dir: core_dir(*dir),
            ratio: *ratio,
            left: Box::new(core_node(first)),
            right: Box::new(core_node(second)),
        },
    }
}

pub const fn core_dir(dir: frame::SplitDirection) -> core::SplitDir {
    match dir {
        frame::SplitDirection::Horizontal => core::SplitDir::Horizontal,
        frame::SplitDirection::Vertical => core::SplitDir::Vertical,
    }
}

pub fn document(groups: &[core::Group]) -> frame::ArrangementDoc {
    let groups = groups.iter().map(|group| frame::ArrangementGroup {
        id: group.id,
        name: group.name.clone(),
        tree: node(&group.tree),
        locked: group.locked,
    });
    frame::ArrangementDoc {
        groups: groups.collect(),
    }
}

pub fn groups(document: &frame::ArrangementDoc) -> Vec<core::Group> {
    let groups = document.groups.iter().map(|group| core::Group {
        id: group.id,
        name: group.name.clone(),
        tree: core_node(&group.tree),
        locked: group.locked,
    });
    groups.collect()
}

pub fn resource(key: core::ResourceKey) -> wire::ResourceKey {
    wire::ResourceKey::new(key.to_bytes()).unwrap()
}

pub fn session(key: core::SessionKey) -> wire::SessionKey {
    wire::SessionKey::new(key.to_bytes()).unwrap()
}

pub const fn core_session(key: wire::SessionKey) -> core::SessionKey {
    core::SessionKey::from_bytes(*key.as_bytes())
}

pub const fn core_resource(key: wire::ResourceKey) -> core::ResourceKey {
    core::ResourceKey::from_bytes(*key.as_bytes())
}

pub const fn revision(old: core::Revision) -> wire::Revision {
    wire::Revision::new(old.get())
}

pub const fn core_revision(old: wire::Revision) -> core::Revision {
    core::Revision(old.get())
}

pub const fn kind(old: core::ResourceKind) -> wire::ResourceKind {
    match old {
        core::ResourceKind::AgentSession => wire::ResourceKind::AgentSession,
        core::ResourceKind::Document => wire::ResourceKind::Document,
        core::ResourceKind::Process => wire::ResourceKind::Process,
        _ => wire::ResourceKind::Terminal,
    }
}

pub fn activation(old: &core::Activation) -> frame::ActivationInfo {
    let state = match old.state {
        core::ExecState::Starting => frame::ExecState::Starting,
        core::ExecState::Running => frame::ExecState::Running,
        core::ExecState::Stopping => frame::ExecState::Stopping,
        core::ExecState::Completed => frame::ExecState::Completed,
        core::ExecState::Failed => frame::ExecState::Failed,
        core::ExecState::Lost => frame::ExecState::Lost,
        core::ExecState::Abandoned => frame::ExecState::Abandoned,
    };
    let outcome = old.outcome.map(|outcome| match outcome {
        core::Outcome::Unobserved => frame::Outcome::Unobserved,
        core::Outcome::Exit(exit) => match (exit.status, exit.signal) {
            (_, Some(signal)) => frame::Outcome::Signaled(signal),
            (Some(code), None) => frame::Outcome::Exited(code),
            (None, None) => frame::Outcome::Unobserved,
        },
    });
    let instance = wire::ServerInstance::new(*old.instance.as_bytes());
    frame::ActivationInfo::new(wire::ActivationId::new(old.id.get()), instance, state)
        .with_outcome(outcome)
}

pub fn refusal(why: &core::Refusal) -> frame::Refusal {
    match why {
        core::Refusal::NotFound => frame::Refusal::NotFound,
        core::Refusal::Conflict { current } => frame::Refusal::Conflict {
            current: revision(*current),
        },
        core::Refusal::Stale { .. } => frame::Refusal::Stale { current: None },
        core::Refusal::NotEmpty { members } => frame::Refusal::NotEmpty { members: *members },
        core::Refusal::InvalidArgument { field, reason } => frame::Refusal::InvalidArgument {
            field: (*field).to_owned(),
            reason: reason.clone(),
        },
        core::Refusal::Unsupported { capability } => frame::Refusal::Unsupported {
            capability: capability.clone(),
        },
        core::Refusal::NameTaken => frame::Refusal::NameTaken,
        core::Refusal::DuplicateOperation => frame::Refusal::DuplicateOperation,
        other => panic!("not expected here: {other:?}"),
    }
}
