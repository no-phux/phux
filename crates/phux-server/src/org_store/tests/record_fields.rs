//! Every field of the `phux-core` records a server stores, in the store and
//! again in the upgrade blob. A field added to one does not compile here until
//! it is listed, and then fails until both newest fixtures fill it.

use phux_core::activation::{Activation, LaunchDiagnostic, ProcIdentity};
use phux_core::project_identity::SessionProject;
use phux_core::resource::{
    AgentLaunch, DocumentLaunch, ProcessLaunch, Provenance, ResumeToken, SurfaceLaunch, TreeLaunch,
};
use phux_core::{
    Actor, Arrangement, Attrs, EntryRef, ExitOutcome, Group, ProgramResume, Resource, Session,
    TerminalLaunch,
};
use phux_frozen::{Fields, fields};

/// The records' fields, where a fixture keeps each kind of record.
pub(crate) fn record_fields(session: &str, resource: &str, arrangement: &str) -> Vec<Fields> {
    let mut types = session_fields(session);
    types.extend(resource_fields(resource));
    types.extend(launch_fields(resource));
    types.extend(arrangement_fields(arrangement));
    types
}

fn session_fields(session: &str) -> Vec<Fields> {
    vec![
        fields!(
            session,
            Session {
                key,
                name,
                lifetime,
                awaiting_organization,
                members,
                arrangement,
                attrs,
                created,
                revision,
                recent
            }
        ),
        fields!(
            format!("{session}.attrs"),
            Attrs {
                project,
                directory,
                host_label,
                repository,
                mission_task,
                project_link
            }
        ),
        fields!(
            format!("{session}.attrs.repository"),
            SessionProject {
                id,
                name,
                checkout,
                branch,
                linked_worktree,
                host
            }
        ),
    ]
}

fn resource_fields(resource: &str) -> Vec<Fields> {
    vec![
        fields!(
            resource,
            Resource {
                key,
                session,
                name,
                kind,
                provenance,
                launch,
                on_exit,
                durable_result,
                activation,
                revision
            }
        ),
        fields!(
            format!("{resource}.provenance"),
            Provenance {
                created_by,
                operation,
                parent
            }
        ),
        fields!(
            format!("{resource}.provenance.created_by"),
            Actor {
                principal,
                client,
                on_behalf_of
            }
        ),
        fields!(
            format!("{resource}.activation"),
            Activation {
                id,
                instance,
                state,
                started,
                ended,
                outcome,
                host_proc,
                diagnostic
            }
        ),
        fields!(
            format!("{resource}.activation.host_proc"),
            ProcIdentity {
                pid,
                pgid,
                start_raw,
                boot_id
            }
        ),
        fields!(
            format!("{resource}.activation.outcome.exit"),
            ExitOutcome { status, signal }
        ),
        fields!(
            format!("{resource}.activation.diagnostic"),
            LaunchDiagnostic { stage, errno }
        ),
    ]
}

fn launch_fields(resource: &str) -> Vec<Fields> {
    vec![
        fields!(
            format!("{resource}.launch.terminal"),
            TerminalLaunch {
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
                size
            }
        ),
        fields!(
            format!("{resource}.launch.terminal.resume"),
            ResumeToken { app, token }
        ),
        fields!(
            format!("{resource}.launch.terminal.program_resume"),
            ProgramResume {
                argv,
                cwd,
                pid,
                started,
                uid,
                time,
                tried,
                trusted,
                env
            }
        ),
        fields!(
            format!("{resource}.launch.agent"),
            AgentLaunch {
                provider,
                native_id
            }
        ),
        fields!(format!("{resource}.launch.tree"), TreeLaunch { target }),
        fields!(
            format!("{resource}.launch.surface"),
            SurfaceLaunch { target }
        ),
        fields!(
            format!("{resource}.launch.document"),
            DocumentLaunch { content_type }
        ),
        fields!(
            format!("{resource}.launch.process"),
            ProcessLaunch { argv, cwd, env }
        ),
    ]
}

fn arrangement_fields(arrangement: &str) -> Vec<Fields> {
    vec![
        fields!(
            arrangement,
            Arrangement {
                key,
                owner,
                groups,
                revision
            }
        ),
        fields!(
            format!("{arrangement}.groups"),
            Group {
                id,
                name,
                tree,
                locked
            }
        ),
        fields!(
            format!("{arrangement}.groups.tree.leaf"),
            EntryRef {
                entry,
                target,
                tabs,
                shown_at
            }
        ),
    ]
}
