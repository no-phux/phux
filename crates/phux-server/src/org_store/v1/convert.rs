//! `phux-core` values to and from their 1.x rows. This is the only file of
//! the format that names `phux-core`, so it is the one a change there edits.

use phux_core::{
    Key16 as _, activation, actor, arrangement, command, keys, org, resource, session,
};

use super::{Key, Stored, stored_enum, stored_struct};
use crate::org_store::v1 as row;

macro_rules! stored_keys {
    ($($key:ident),+ $(,)?) => {$(
        impl Stored for keys::$key {
            type Row = Key;
            fn to_row(&self) -> Key {
                Key(self.to_bytes())
            }
            fn from_row(row: Key) -> Self {
                Self::from_bytes(row.0)
            }
        }
    )+};
}
stored_keys!(
    AuthorityId,
    SessionKey,
    ResourceKey,
    ArrangementKey,
    WorkspaceKey,
    OperationId,
    InstanceId,
);

macro_rules! stored_numbers {
    ($($number:ty),+ $(,)?) => {$(
        impl Stored for $number {
            type Row = u64;
            fn to_row(&self) -> u64 {
                self.0
            }
            fn from_row(row: u64) -> Self {
                Self(row)
            }
        }
    )+};
}
stored_numbers!(keys::Revision, keys::ActivationId, activation::Stamp);

stored_struct! {
    session::Session => row::Session {
        key, name, lifetime, awaiting_organization, members, arrangement, attrs, created,
        revision, recent,
    }
    session::Attrs => row::Attrs {
        project, directory, host_label, repository, mission_task, project_link,
    }
    phux_core::project_identity::SessionProject => row::SessionProject {
        id, name, checkout, branch, linked_worktree, host,
    }
    resource::Resource => row::Resource {
        key, session, name, kind, provenance, launch, on_exit, durable_result, activation,
        revision,
    }
    resource::Provenance => row::Provenance { created_by, operation, parent }
    actor::Actor => row::Actor { principal, client, on_behalf_of }
    activation::Activation => row::Activation {
        id, instance, state, started, ended, outcome, host_proc, diagnostic,
    }
    phux_core::ExitOutcome => row::ExitOutcome { status, signal }
    activation::ProcIdentity => row::ProcIdentity { pid, pgid, start_raw, boot_id }
    activation::LaunchDiagnostic => row::LaunchDiagnostic { stage, errno }
    arrangement::Arrangement => row::Arrangement { key, owner, groups, revision }
    arrangement::Group => row::Group { id, name, tree, locked }
    arrangement::EntryRef => row::EntryRef { entry, target, tabs, shown_at }
    resource::ResumeToken => row::ResumeToken { app, token }
    phux_core::ProgramResume => row::ProgramResume {
        argv, cwd, pid, started, uid, time, tried, trusted, env,
    }
    resource::AgentLaunch => row::AgentLaunch { provider, native_id }
    resource::TreeLaunch => row::TreeLaunch { target }
    resource::SurfaceLaunch => row::SurfaceLaunch { target }
    resource::DocumentLaunch => row::DocumentLaunch { content_type }
    resource::ProcessLaunch => row::ProcessLaunch { argv, cwd, env }
    org::Receipt => row::Receipt { operation, actor, op, at, reply, undo }
    org::Undo => row::Undo { inverse, pins }
    org::RevisionPin => row::RevisionPin { record, revision }
    command::NewResource => row::NewResource {
        kind, name, launch, on_exit, parent, launch_mode,
    }
    command::SourcePin => row::SourcePin { session, expected }
    command::Created => row::Created { session, resource, arrangement, entry }
}

stored_enum! {
    activation::SessionLifetime => SessionLifetime { Persistent, Ephemeral }
    activation::ExitPolicy => ExitPolicy { Remove, Retain }
    activation::ExecState => ExecState {
        Starting, Running, Stopping, Completed, Failed, Lost, Abandoned,
    }
    activation::Outcome => Outcome { Exit(exit), Unobserved }
    activation::LaunchStage => LaunchStage { Pty, Spawn, Cwd, Exec, Handshake, Engine }
    actor::PrincipalId => PrincipalId { Owner, Credential(name), System }
    resource::ResourceKind => ResourceKind {
        Terminal, AgentSession, AccessibilityTree, PixelSurface, Document, Process,
    }
    arrangement::ArrangementOwner => ArrangementOwner { Session(key), Workspace(key) }
    arrangement::SplitDir => SplitDir { Horizontal, Vertical }
    arrangement::LayoutNode<arrangement::EntryRef> => LayoutNode {
        Leaf(entry), Split { dir, ratio, left, right },
    }
    arrangement::EntryTarget => EntryTarget { Member(key), Satellite { host, id } }
    org::RecordRef => RecordRef { Session(key), Resource(key), Arrangement(key) }
    org::InverseEdit => InverseEdit {
        Membership { resource, to },
        Intake { session, awaiting_organization },
        Arrangement { key, groups },
    }
    command::LaunchMode => LaunchMode { Immediate, Deferred }
    command::TerminateMode => TerminateMode { Graceful, Force }
    command::CreatePlacement => CreatePlacement {
        NewGroup, Beside { entry, resource, instance, activation, dir, ratio },
    }
    command::Reply => Reply {
        Ok { revision, created },
        Ensured { session, revision, created },
        Accepted { created },
    }
    command::Op => Op {
        SessionCreate { name, lifetime, attrs, resource },
        SessionEnsure { name, lifetime, attrs, resource },
        SessionRename { session, name },
        SessionSetProject { session, project },
        SessionSetLifetime { session, lifetime },
        SessionDelete { session },
        SessionKill { session },
        ResourceCreate { session, resource, placement },
        ResourceMove { resource, from, from_expected, to, to_expected },
        ResourceMoveMany { resources, sources, to, to_expected },
        InboxResolve { session, expected },
        OrganizationUndo { original, expected },
        ResourceRename { resource, name },
        ResourceTerminate { resource, activation, mode },
        ResourceRemove { resource },
        ResourceRelaunch { resource, expected, launch },
        ArrangementReplace { owner, expected, groups, slot_tabs },
        ArrangementLock { owner, group, locked },
        ActivationStarted { resource, activation, proc },
        ActivationEnded { resource, activation, state, outcome, diagnostic },
        ActivationLost { resource, activation },
        ResourceLaunchReported { resource, activation, launch },
    }
}

impl Stored for resource::LaunchSpec {
    type Row = row::LaunchSpec;

    fn to_row(&self) -> Self::Row {
        match self {
            Self::Terminal(launch) => row::LaunchSpec::Terminal(launch.to_row()),
            Self::Agent(launch) => row::LaunchSpec::Agent(launch.to_row()),
            Self::Tree(launch) => row::LaunchSpec::Tree(launch.to_row()),
            Self::Surface(launch) => row::LaunchSpec::Surface(launch.to_row()),
            Self::Document(launch) => row::LaunchSpec::Document(launch.to_row()),
            Self::Process(launch) => row::LaunchSpec::Process(launch.to_row()),
            // `phux-core` marks the enum non-exhaustive, so a new launch
            // compiles here and only the row can refuse it.
            _ => row::LaunchSpec::Unstored,
        }
    }

    fn from_row(row: Self::Row) -> Self {
        match row {
            row::LaunchSpec::Terminal(launch) => Self::Terminal(Stored::from_row(launch)),
            row::LaunchSpec::Agent(launch) => Self::Agent(Stored::from_row(launch)),
            row::LaunchSpec::Tree(launch) => Self::Tree(Stored::from_row(launch)),
            row::LaunchSpec::Surface(launch) => Self::Surface(Stored::from_row(launch)),
            row::LaunchSpec::Document(launch) => Self::Document(Stored::from_row(launch)),
            row::LaunchSpec::Process(launch) => Self::Process(Stored::from_row(launch)),
            row::LaunchSpec::Unstored => unreachable!("serde never reads a skipped variant"),
        }
    }
}

impl Stored for resource::TerminalLaunch {
    type Row = row::TerminalLaunch;

    fn to_row(&self) -> Self::Row {
        let Self {
            argv,
            cwd,
            env,
            restore,
            resume,
            notify,
            last_cwd,
            pane_id,
            parent,
            program_resume,
            size,
        } = self;
        row::TerminalLaunch {
            argv: argv.to_row(),
            cwd: cwd.to_row(),
            env: env.to_row(),
            restore: restore.clone(),
            resume: resume.to_row(),
            notify: notify.to_row(),
            last_cwd: last_cwd.to_row(),
            pane_id: *pane_id,
            parent: *parent,
            program_resume: program_resume.to_row(),
            size: *size,
        }
    }

    fn from_row(row: Self::Row) -> Self {
        // The store is a file someone can edit, so a resume command is
        // checked again; the rest of the launch stands without it.
        let program_resume = Option::<Box<phux_core::ProgramResume>>::from_row(row.program_resume)
            .filter(|resume| resume.is_valid());
        Self {
            argv: row.argv,
            cwd: row.cwd,
            env: row.env,
            restore: row.restore,
            resume: Stored::from_row(row.resume),
            notify: row.notify,
            last_cwd: row.last_cwd,
            pane_id: row.pane_id,
            parent: row.parent,
            program_resume,
            size: row.size,
        }
    }
}
