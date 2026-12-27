//! Conversions between `phux-core`'s organization types and their
//! `phux-protocol` encodings (R02: core does not depend on the protocol).
//!
//! Keys are the same 16 bytes on both sides; a wire key is never all zero,
//! so a core key that is (no minted key is) converts to `None`.

use phux_core::Key16 as _;
use phux_protocol::ids as wire;
use phux_protocol::wire::frame;

mod event;
pub use event::event;

/// A core session key on the wire.
#[must_use]
pub fn session_key(key: phux_core::SessionKey) -> Option<wire::SessionKey> {
    wire::SessionKey::new(key.to_bytes())
}

/// A core resource key on the wire.
#[must_use]
pub fn resource_key(key: phux_core::ResourceKey) -> Option<wire::ResourceKey> {
    wire::ResourceKey::new(key.to_bytes())
}

/// A core arrangement key on the wire.
#[must_use]
pub(crate) fn arrangement_key(key: phux_core::ArrangementKey) -> Option<wire::ArrangementKey> {
    wire::ArrangementKey::new(key.to_bytes())
}

#[must_use]
pub(crate) const fn core_session_key(key: &wire::SessionKey) -> phux_core::SessionKey {
    phux_core::SessionKey::from_bytes(*key.as_bytes())
}

#[must_use]
pub(crate) const fn core_resource_key(key: &wire::ResourceKey) -> phux_core::ResourceKey {
    phux_core::ResourceKey::from_bytes(*key.as_bytes())
}

#[must_use]
pub(crate) const fn core_arrangement_key(key: &wire::ArrangementKey) -> phux_core::ArrangementKey {
    phux_core::ArrangementKey::from_bytes(*key.as_bytes())
}

#[must_use]
pub(crate) const fn core_operation(op: &wire::OperationId) -> phux_core::OperationId {
    phux_core::OperationId::from_bytes(*op.as_bytes())
}

/// A core operation id on the wire.
#[must_use]
pub fn operation(op: phux_core::OperationId) -> Option<wire::OperationId> {
    wire::OperationId::new(op.to_bytes())
}

/// A revision on the wire.
#[must_use]
pub const fn revision(r: phux_core::Revision) -> wire::Revision {
    wire::Revision::new(r.get())
}

#[must_use]
pub(crate) const fn activation_id(a: phux_core::ActivationId) -> wire::ActivationId {
    wire::ActivationId::new(a.get())
}

/// A lifetime on the wire.
#[must_use]
pub const fn lifetime(l: phux_core::SessionLifetime) -> frame::SessionLifetime {
    match l {
        phux_core::SessionLifetime::Persistent => frame::SessionLifetime::Persistent,
        phux_core::SessionLifetime::Ephemeral => frame::SessionLifetime::Ephemeral,
    }
}

/// An execution state on the wire.
#[must_use]
pub const fn exec_state(s: phux_core::ExecState) -> frame::ExecState {
    match s {
        phux_core::ExecState::Starting => frame::ExecState::Starting,
        phux_core::ExecState::Running => frame::ExecState::Running,
        phux_core::ExecState::Stopping => frame::ExecState::Stopping,
        phux_core::ExecState::Completed => frame::ExecState::Completed,
        phux_core::ExecState::Failed => frame::ExecState::Failed,
        phux_core::ExecState::Lost => frame::ExecState::Lost,
        phux_core::ExecState::Abandoned => frame::ExecState::Abandoned,
    }
}

/// An outcome on the wire. Absent exit evidence never implies success.
#[must_use]
pub const fn outcome(o: phux_core::Outcome) -> frame::Outcome {
    match o {
        phux_core::Outcome::Unobserved => frame::Outcome::Unobserved,
        phux_core::Outcome::Exit(exit) => match (exit.status, exit.signal) {
            (_, Some(signal)) => frame::Outcome::Signaled(signal),
            (Some(status), None) => frame::Outcome::Exited(status),
            (None, None) => frame::Outcome::Unobserved,
        },
    }
}

/// One truthful execution projection for inventory and creation receipts.
#[must_use]
pub fn activation(a: &phux_core::Activation, pending: bool) -> frame::ActivationInfo {
    frame::ActivationInfo::new(
        activation_id(a.id),
        wire::ServerInstance::new(*a.instance.as_bytes()),
        exec_state(a.state),
    )
    .with_outcome(a.outcome.map(outcome))
    .with_evidence(a.diagnostic.map(launch_diagnostic), pending)
    // Only reconciliation ends a launch unobserved; a launch that failed
    // records an exit, though an unknown one reads as unobserved on the wire.
    .with_launch_interrupted(
        a.state == phux_core::ExecState::Failed
            && a.outcome == Some(phux_core::Outcome::Unobserved),
    )
}

const fn launch_diagnostic(d: phux_core::LaunchDiagnostic) -> phux_protocol::api::LaunchDiagnostic {
    use phux_core::LaunchStage as C;
    use phux_protocol::api::LaunchStage as W;
    let stage = match d.stage {
        C::Pty => W::Pty,
        C::Spawn => W::Spawn,
        C::Cwd => W::Cwd,
        C::Exec => W::Exec,
        C::Handshake => W::Handshake,
        C::Engine => W::Engine,
    };
    phux_protocol::api::LaunchDiagnostic {
        stage,
        errno: d.errno,
    }
}

/// A core verb on the wire.
#[must_use]
pub const fn verb(v: phux_core::Verb) -> phux_protocol::kinds::Verb {
    use phux_protocol::kinds::Verb as W;
    match v {
        phux_core::Verb::Observe => W::Inventory,
        phux_core::Verb::Interact => W::Input,
        phux_core::Verb::Organize => W::Organize,
        phux_core::Verb::Create => W::Create,
        phux_core::Verb::Terminate => W::Terminate,
    }
}

/// A core refusal on the wire.
#[must_use]
pub fn refusal(r: &phux_core::Refusal) -> frame::Refusal {
    use phux_core::Refusal as R;
    match r {
        R::Unauthorized { verb: v } => frame::Refusal::Unauthorized { verb: verb(*v) },
        R::NotFound => frame::Refusal::NotFound,
        R::Conflict { current } => frame::Refusal::Conflict {
            current: revision(*current),
        },
        R::Stale { current } => frame::Refusal::Stale {
            current: current.map(activation_id),
        },
        R::NotEmpty { members } => frame::Refusal::NotEmpty { members: *members },
        R::Unsupported { capability } => frame::Refusal::Unsupported {
            capability: capability.clone(),
        },
        R::InvalidArgument { field, reason } => frame::Refusal::InvalidArgument {
            field: (*field).to_owned(),
            reason: reason.clone(),
        },
        R::NameTaken => frame::Refusal::NameTaken,
        R::ExecutionUncertain => frame::Refusal::ExecutionUncertain,
        R::DuplicateOperation => frame::Refusal::DuplicateOperation,
        R::StoreFailure { reason } => frame::Refusal::StoreFailure {
            reason: reason.clone(),
        },
    }
}

/// A core launch spec on the wire.
#[must_use]
pub fn launch(spec: &phux_core::LaunchSpec) -> frame::LaunchSpec {
    match spec {
        phux_core::LaunchSpec::Terminal(t) => frame::LaunchSpec::new(t.argv.clone())
            .with_cwd(t.cwd.as_ref().map(|p| p.to_string_lossy().into_owned()))
            .with_env(t.env.clone())
            .with_restore(t.restore.clone())
            .with_size(t.size),
        phux_core::LaunchSpec::Process(p) => frame::LaunchSpec::new(p.argv.clone())
            .with_cwd(p.cwd.as_ref().map(|p| p.to_string_lossy().into_owned()))
            .with_env(p.env.clone()),
        phux_core::LaunchSpec::Agent(a) => frame::LaunchSpec::new(vec![a.provider.clone()])
            .with_restore(a.native_id.as_ref().map(|id| id.as_bytes().to_vec())),
        _ => frame::LaunchSpec::default(),
    }
}

/// Attributes on the wire, as `(name, value)` pairs.
#[must_use]
pub fn attrs(a: &phux_core::Attrs) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Some(link) = &a.project_link {
        out.push((LINK.to_owned(), link.clone()));
    }
    if let Some(project) = &a.project {
        out.push(("project".to_owned(), project.clone()));
    }
    if let Some(dir) = &a.directory {
        out.push(("directory".to_owned(), dir.to_string_lossy().into_owned()));
    }
    if let Some(host) = &a.host_label {
        out.push(("host".to_owned(), host.clone()));
    }
    if let Some(repository) = &a.repository {
        out.extend(repository.to_attrs());
    }
    if let Some(task) = &a.mission_task {
        out.push(("mission.task".to_owned(), task.clone()));
    }
    out
}

const LINK: &str = phux_core::project_identity::attr::LINK;

/// An arrangement owner on the wire.
#[must_use]
pub fn owner(o: phux_core::ArrangementOwner) -> Option<frame::ArrangementOwner> {
    match o {
        phux_core::ArrangementOwner::Session(k) => {
            session_key(k).map(frame::ArrangementOwner::Session)
        }
        phux_core::ArrangementOwner::Workspace(k) => {
            wire::WorkspaceKey::new(k.to_bytes()).map(frame::ArrangementOwner::Workspace)
        }
    }
}

fn node(n: &phux_core::LayoutNode<phux_core::EntryRef>) -> Option<frame::ArrangementNode> {
    Some(match n {
        phux_core::LayoutNode::Leaf(entry) => frame::ArrangementNode::Leaf(wire_entry(entry)?),
        phux_core::LayoutNode::Split {
            dir,
            ratio,
            left,
            right,
        } => frame::ArrangementNode::Split {
            dir: match dir {
                phux_core::SplitDir::Horizontal => frame::SplitDirection::Horizontal,
                phux_core::SplitDir::Vertical => frame::SplitDirection::Vertical,
            },
            ratio: *ratio,
            first: Box::new(node(left)?),
            second: Box::new(node(right)?),
        },
    })
}

/// A core entry, slot tabs included, as its wire form.
fn wire_entry(entry: &phux_core::EntryRef) -> Option<frame::EntryRef> {
    let target = match &entry.target {
        phux_core::EntryTarget::Member(k) => frame::EntryTarget::Member(resource_key(*k)?),
        phux_core::EntryTarget::Satellite { host, id } => frame::EntryTarget::Satellite {
            host: wire::SatelliteHost::new(host.clone()),
            id: *id,
        },
    };
    let mut wire = frame::EntryRef::new(entry.entry, target);
    wire.tabs = entry.tabs.iter().map(wire_entry).collect::<Option<_>>()?;
    wire.shown_at = entry.shown_at;
    Some(wire)
}

/// Core groups as a wire document. Entries the wire cannot carry (a zero
/// key) drop their group.
#[must_use]
pub fn document(groups: &[phux_core::Group]) -> frame::ArrangementDoc {
    frame::ArrangementDoc {
        groups: groups
            .iter()
            .filter_map(|g| {
                Some(frame::ArrangementGroup {
                    id: g.id,
                    name: g.name.clone(),
                    tree: node(&g.tree)?,
                    locked: g.locked,
                })
            })
            .collect(),
    }
}

/// A principal's stable wire id: the first 16 bytes of the SHA-256 of its
/// label (`owner`, `system`, or the credential name).
#[must_use]
pub(crate) fn principal_id(principal: &phux_core::PrincipalId) -> Option<wire::PrincipalId> {
    match principal {
        phux_core::PrincipalId::Owner => digest_id(b"owner"),
        phux_core::PrincipalId::System => digest_id(b"system"),
        phux_core::PrincipalId::Credential(name) => digest_id(name.as_bytes()),
    }
}

fn digest_id(label: &[u8]) -> Option<wire::PrincipalId> {
    use sha2::Digest as _;
    let digest = sha2::Sha256::digest(label);
    let mut bytes = [0_u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    wire::PrincipalId::new(bytes)
}

#[cfg(test)]
mod tests;
