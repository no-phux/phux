//! `receipts.receipt`: what an operation asked for, what it answered, and how
//! to undo it.

use serde::{Deserialize, Serialize};

use super::Key;
use super::launch::LaunchSpec;
use super::records::{
    Actor, ArrangementOwner, Attrs, ExecState, ExitPolicy, Group, LaunchDiagnostic, Outcome,
    ProcIdentity, ResourceKind, SessionLifetime, SplitDir,
};

#[derive(Serialize, Deserialize)]
pub(crate) struct Receipt {
    pub(crate) operation: Key,
    pub(crate) actor: Actor,
    pub(crate) op: Op,
    pub(crate) at: u64,
    pub(crate) reply: Reply,
    #[serde(default)]
    pub(crate) undo: Option<Undo>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Op {
    SessionCreate {
        name: String,
        lifetime: SessionLifetime,
        attrs: Attrs,
        resource: Option<NewResource>,
    },
    SessionEnsure {
        name: String,
        lifetime: SessionLifetime,
        attrs: Attrs,
        resource: Option<NewResource>,
    },
    SessionRename {
        session: Key,
        name: String,
    },
    SessionSetProject {
        session: Key,
        project: Option<String>,
    },
    SessionSetLifetime {
        session: Key,
        lifetime: SessionLifetime,
    },
    SessionDelete {
        session: Key,
    },
    SessionKill {
        session: Key,
    },
    ResourceCreate {
        session: Option<Key>,
        resource: NewResource,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        placement: Option<CreatePlacement>,
    },
    ResourceMove {
        resource: Key,
        from: Key,
        from_expected: u64,
        to: Key,
        to_expected: u64,
    },
    ResourceMoveMany {
        resources: Vec<Key>,
        sources: Vec<SourcePin>,
        to: Key,
        to_expected: u64,
    },
    InboxResolve {
        session: Key,
        expected: u64,
    },
    OrganizationUndo {
        original: Key,
        expected: Vec<RevisionPin>,
    },
    ResourceRename {
        resource: Key,
        name: Option<String>,
    },
    ResourceTerminate {
        resource: Key,
        activation: u64,
        mode: TerminateMode,
    },
    ResourceRemove {
        resource: Key,
    },
    ResourceRelaunch {
        resource: Key,
        expected: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        launch: Option<LaunchSpec>,
    },
    ArrangementReplace {
        owner: ArrangementOwner,
        expected: u64,
        groups: Vec<Group>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        slot_tabs: bool,
    },
    ArrangementLock {
        owner: ArrangementOwner,
        group: [u8; 16],
        locked: bool,
    },
    ActivationStarted {
        resource: Key,
        activation: u64,
        proc: Option<ProcIdentity>,
    },
    ActivationEnded {
        resource: Key,
        activation: u64,
        state: ExecState,
        outcome: Outcome,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        diagnostic: Option<LaunchDiagnostic>,
    },
    ActivationLost {
        resource: Key,
        activation: u64,
    },
    ResourceLaunchReported {
        resource: Key,
        activation: u64,
        launch: LaunchSpec,
    },
}

#[derive(Serialize, Deserialize)]
pub(crate) struct NewResource {
    pub(crate) kind: ResourceKind,
    #[serde(default)]
    pub(crate) name: Option<String>,
    #[serde(default)]
    pub(crate) launch: Option<LaunchSpec>,
    pub(crate) on_exit: ExitPolicy,
    #[serde(default)]
    pub(crate) parent: Option<Key>,
    #[serde(default)]
    pub(crate) launch_mode: LaunchMode,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum LaunchMode {
    #[default]
    Immediate,
    Deferred,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CreatePlacement {
    NewGroup,
    Beside {
        entry: [u8; 16],
        resource: Key,
        instance: Key,
        activation: u64,
        dir: SplitDir,
        ratio: f32,
    },
}

#[derive(Serialize, Deserialize)]
pub(crate) struct SourcePin {
    pub(crate) session: Key,
    pub(crate) expected: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TerminateMode {
    Graceful,
    Force,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Reply {
    Ok {
        revision: Option<u64>,
        created: Created,
    },
    Ensured {
        session: Key,
        revision: u64,
        created: bool,
    },
    Accepted {
        created: Created,
    },
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Created {
    #[serde(default)]
    pub(crate) session: Option<Key>,
    #[serde(default)]
    pub(crate) resource: Option<Key>,
    #[serde(default)]
    pub(crate) arrangement: Option<Key>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) entry: Option<[u8; 16]>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Undo {
    pub(crate) inverse: Vec<InverseEdit>,
    pub(crate) pins: Vec<RevisionPin>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum InverseEdit {
    Membership {
        resource: Key,
        to: Key,
    },
    Intake {
        session: Key,
        awaiting_organization: bool,
    },
    Arrangement {
        key: Key,
        groups: Vec<Group>,
    },
}

#[derive(Serialize, Deserialize)]
pub(crate) struct RevisionPin {
    pub(crate) record: RecordRef,
    pub(crate) revision: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RecordRef {
    Session(Key),
    Resource(Key),
    Arrangement(Key),
}
