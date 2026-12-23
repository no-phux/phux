//! Translating wire commands into core ops and core replies back into results.

use phux_core::{Op, Refusal, ResourceKind};
use phux_protocol::wire::frame::{Command, LiveTarget, RecordRevision};

use crate::org_wire as ow;
use crate::state::ServerState;

/// A request's lifetime in core, or the refusal for one core cannot express.
fn request_lifetime(
    lifetime: phux_protocol::wire::frame::SessionLifetime,
) -> Result<phux_core::SessionLifetime, Refusal> {
    ow::core_lifetime(lifetime).ok_or_else(|| Refusal::Unsupported {
        capability: "this session lifetime".to_owned(),
    })
}

/// The wire command as a core operation, or the refusal for an argument
/// core cannot express. `None` for a read or a non-organization command.
/// The Terminal a session create or ensure launches with the session.
fn first_terminal(launch: &phux_protocol::wire::frame::LaunchSpec) -> phux_core::NewResource {
    phux_core::NewResource {
        kind: ResourceKind::Terminal,
        name: None,
        launch: ow::core_launch(ResourceKind::Terminal, launch),
        on_exit: phux_core::ExitPolicy::Remove,
        parent: None,
        launch_mode: phux_core::LaunchMode::Immediate,
    }
}

#[allow(clippy::too_many_lines, reason = "one arm per organization command")]
pub(crate) fn translate(
    s: &ServerState,
    command: Command,
) -> Option<(phux_core::OperationId, Result<Op, Refusal>)> {
    let rev = ow::core_revision;
    Some(match command {
        Command::SessionCreate {
            operation,
            name,
            lifetime,
            attrs,
            launch,
        } => (
            ow::core_operation(&operation),
            request_lifetime(lifetime).map(|lifetime| Op::SessionCreate {
                name,
                lifetime,
                attrs: ow::core_attrs(&attrs),
                resource: launch.map(|launch| first_terminal(&launch)),
            }),
        ),
        Command::SessionEnsure {
            operation,
            name,
            lifetime,
            attrs,
            launch,
        } => (
            ow::core_operation(&operation),
            request_lifetime(lifetime).map(|lifetime| Op::SessionEnsure {
                name,
                lifetime,
                attrs: ow::core_attrs(&attrs),
                resource: launch.map(|launch| first_terminal(&launch)),
            }),
        ),
        Command::SessionRename {
            operation,
            session,
            name,
        } => (
            ow::core_operation(&operation),
            Ok(Op::SessionRename {
                session: ow::core_session_key(&session),
                name,
            }),
        ),
        Command::SessionSetProject {
            operation,
            session,
            project,
        } => (
            ow::core_operation(&operation),
            Ok(Op::SessionSetProject {
                session: ow::core_session_key(&session),
                project,
            }),
        ),
        Command::SessionSetLifetime {
            operation,
            session,
            lifetime,
        } => (
            ow::core_operation(&operation),
            request_lifetime(lifetime).map(|lifetime| Op::SessionSetLifetime {
                session: ow::core_session_key(&session),
                lifetime,
            }),
        ),
        Command::SessionDelete { operation, session } => (
            ow::core_operation(&operation),
            Ok(Op::SessionDelete {
                session: ow::core_session_key(&session),
            }),
        ),
        Command::ResourceCreate {
            operation,
            session,
            kind,
            launch,
            name,
            on_exit,
            launch_mode,
            placement,
            retain_secs,
        } => {
            let first = s.org().receipt(&ow::core_operation(&operation)).is_none();
            let op = validate_create(
                kind,
                launch.as_deref(),
                placement.is_some(),
                on_exit,
                launch_mode,
                first,
            )
            .and_then(|created| match created {
                (kind, _) if retain_secs.is_some() && kind != ResourceKind::Terminal => {
                    Err(Refusal::InvalidArgument {
                        field: "retain_secs",
                        reason: "only a Terminal keeps its screen after exit".to_owned(),
                    })
                }
                created => Ok(created),
            })
            .map(|(kind, on_exit)| Op::ResourceCreate {
                placement: placement.as_deref().map(core_placement),
                session: Some(ow::core_session_key(&session)),
                resource: phux_core::NewResource {
                    kind,
                    name,
                    launch: launch
                        .as_deref()
                        .and_then(|launch| ow::core_launch(kind, launch))
                        .or_else(|| {
                            (kind == ResourceKind::Terminal).then(|| {
                                    phux_core::LaunchSpec::Terminal(
                                        phux_core::TerminalLaunch::default(),
                                    )
                                })
                        }),
                    // ADR-0124: a Terminal asked to be retained, or any under
                    // `defaults.retain-on-exit`, is kept on exit as a spawned
                    // one is, so it keeps its leaf.
                    on_exit: if kind == ResourceKind::Terminal
                        && (retain_secs.is_some() || s.config().retain.by_default)
                    {
                        phux_core::ExitPolicy::Retain
                    } else {
                        on_exit
                    },
                    parent: None,
                    launch_mode: ow::core_launch_mode(launch_mode),
                },
            });
            (ow::core_operation(&operation), op)
        }
        Command::ResourceMove {
            operation,
            resource,
            from,
            from_expected,
            to,
            to_expected,
        } => (
            ow::core_operation(&operation),
            Ok(Op::ResourceMove {
                resource: ow::core_resource_key(&resource),
                from: ow::core_session_key(&from),
                from_expected: rev(from_expected),
                to: ow::core_session_key(&to),
                to_expected: rev(to_expected),
            }),
        ),
        Command::ResourceMoveMany {
            operation,
            items,
            to,
            to_expected,
        } => {
            let mut sources: Vec<phux_core::SourcePin> = Vec::new();
            for item in &items {
                let pin = phux_core::SourcePin {
                    session: ow::core_session_key(&item.from),
                    expected: rev(item.from_expected),
                };
                if !sources.contains(&pin) {
                    sources.push(pin);
                }
            }
            (
                ow::core_operation(&operation),
                Ok(Op::ResourceMoveMany {
                    resources: items
                        .iter()
                        .map(|item| ow::core_resource_key(&item.resource))
                        .collect(),
                    sources,
                    to: ow::core_session_key(&to),
                    to_expected: rev(to_expected),
                }),
            )
        }
        Command::ResourceRename {
            operation,
            resource,
            name,
        } => (
            ow::core_operation(&operation),
            Ok(Op::ResourceRename {
                resource: ow::core_resource_key(&resource),
                name,
            }),
        ),
        Command::ProcessStop {
            operation,
            resource,
            activation,
            instance,
        } => (
            ow::core_operation(&operation),
            process_stop(
                s,
                ow::core_resource_key(&resource),
                ow::core_activation_id(activation),
                instance,
            ),
        ),
        Command::ResourceTerminate {
            operation,
            target,
            mode,
        } => (
            ow::core_operation(&operation),
            terminate_op(s, &target, mode),
        ),
        Command::ResourceRemove {
            operation,
            resource,
        } => (
            ow::core_operation(&operation),
            Ok(Op::ResourceRemove {
                resource: ow::core_resource_key(&resource),
            }),
        ),
        Command::ResourceRelaunch {
            operation,
            resource,
            expected,
        } => (
            ow::core_operation(&operation),
            super::launch_admission::relaunch_op(s, operation, resource, expected),
        ),
        Command::InboxResolve {
            operation,
            session,
            expected,
        } => (
            ow::core_operation(&operation),
            Ok(Op::InboxResolve {
                session: ow::core_session_key(&session),
                expected: rev(expected),
            }),
        ),
        Command::OrganizationUndo {
            operation,
            undo,
            expected,
        } => (
            ow::core_operation(&operation),
            Ok(Op::OrganizationUndo {
                original: ow::core_operation(&undo),
                expected: expected.iter().map(|pin| record_pin(s, pin)).collect(),
            }),
        ),
        Command::ArrangementReplace {
            operation,
            arrangement,
            expected,
            document,
            slot_tabs,
        } => {
            let key = ow::core_arrangement_key(&arrangement);
            let op = match (
                s.org().arrangement(&key).map(|a| a.owner),
                ow::core_groups(&document),
            ) {
                (None, _) => Err(Refusal::NotFound),
                (_, None) => Err(Refusal::InvalidArgument {
                    field: "document",
                    reason: "an entry targets a kind this server does not know".to_owned(),
                }),
                (Some(owner), Some(groups)) => Ok(Op::ArrangementReplace {
                    owner,
                    expected: rev(expected),
                    groups,
                    slot_tabs,
                }),
            };
            (ow::core_operation(&operation), op)
        }
        Command::ArrangementLock {
            operation,
            arrangement,
            group,
            locked,
        } => {
            let key = ow::core_arrangement_key(&arrangement);
            let op = s
                .org()
                .arrangement(&key)
                .map_or(Err(Refusal::NotFound), |a| {
                    Ok(Op::ArrangementLock {
                        owner: a.owner,
                        group,
                        locked,
                    })
                });
            (ow::core_operation(&operation), op)
        }
        _ => return None,
    })
}

/// Pin the recorded execution, even when the server has since restarted.
fn process_stop(
    s: &ServerState,
    resource: phux_core::ResourceKey,
    activation: phux_core::ActivationId,
    instance: phux_protocol::ids::ServerInstance,
) -> Result<Op, Refusal> {
    let record = s.org().resource(&resource).ok_or(Refusal::NotFound)?;
    if record.kind != ResourceKind::Process {
        return Err(Refusal::InvalidArgument {
            field: "resource",
            reason: "expected a process".into(),
        });
    }
    let current = record
        .activation
        .as_ref()
        .ok_or(Refusal::Stale { current: None })?;
    if current.id != activation || current.instance.as_bytes() != instance.as_bytes() {
        return Err(Refusal::Stale {
            current: Some(current.id),
        });
    }
    if current.state == phux_core::ExecState::Lost && current.host_proc.is_none() {
        return Err(Refusal::ExecutionUncertain);
    }
    Ok(Op::ResourceTerminate {
        resource,
        activation,
        mode: phux_core::TerminateMode::Force,
    })
}

/// `RESOURCE_TERMINATE`'s live handle must name a local resource of this instance.
fn terminate_op(
    s: &ServerState,
    target: &LiveTarget,
    mode: phux_protocol::wire::frame::TerminateMode,
) -> Result<Op, Refusal> {
    if target.instance != s.idspace.instance() {
        return Err(Refusal::Stale { current: None });
    }
    let id = s
        .idspace
        .resource_from_wire(&target.resource)
        .ok_or(Refusal::NotFound)?;
    let key = s.registry().resource_key(id).ok_or(Refusal::NotFound)?;
    Ok(Op::ResourceTerminate {
        resource: key,
        activation: ow::core_activation_id(target.activation),
        mode: ow::core_terminate_mode(mode),
    })
}

/// An undo's expected revision as a core pin: the key names a session, a
/// resource, or an arrangement, whichever exists.
fn record_pin(s: &ServerState, pin: &RecordRevision) -> phux_core::RevisionPin {
    let record = [
        phux_core::RecordRef::Session(phux_core::SessionKey::from_bytes(pin.key)),
        phux_core::RecordRef::Resource(phux_core::ResourceKey::from_bytes(pin.key)),
        phux_core::RecordRef::Arrangement(phux_core::ArrangementKey::from_bytes(pin.key)),
    ]
    .into_iter()
    .find(|record| s.org().revision_of(*record).is_some())
    .unwrap_or_else(|| phux_core::RecordRef::Session(phux_core::SessionKey::from_bytes(pin.key)));
    phux_core::RevisionPin {
        record,
        revision: ow::core_revision(pin.revision),
    }
}

fn validate_create(
    kind: phux_protocol::ids::ResourceKind,
    launch: Option<&phux_protocol::wire::frame::LaunchSpec>,
    placed: bool,
    on_exit: phux_protocol::wire::frame::ExitPolicy,
    mode: phux_protocol::wire::frame::LaunchMode,
    first: bool,
) -> Result<(ResourceKind, phux_core::ExitPolicy), Refusal> {
    match kind {
        phux_protocol::ids::ResourceKind::Process => {
            validate_process_create(launch, placed, on_exit, mode, first)
        }
        _ if first && placed => launch.map_or(Ok(()), validate_placed_launch),
        _ => Ok(()),
    }
    .map_err(|reason| Refusal::InvalidArgument {
        field: "launch",
        reason,
    })?;
    let kind = crate::id_bridge::core_kind(kind).ok_or_else(|| Refusal::Unsupported {
        capability: "this resource kind".to_owned(),
    })?;
    let on_exit = ow::core_exit_policy(on_exit).ok_or_else(|| Refusal::Unsupported {
        capability: "this exit policy".to_owned(),
    })?;
    Ok((kind, on_exit))
}

fn validate_placed_launch(launch: &phux_protocol::wire::frame::LaunchSpec) -> Result<(), String> {
    launch.validate_terminal()?;
    validate_cwd(launch)
}

fn validate_process_create(
    launch: Option<&phux_protocol::wire::frame::LaunchSpec>,
    placed: bool,
    on_exit: phux_protocol::wire::frame::ExitPolicy,
    mode: phux_protocol::wire::frame::LaunchMode,
    first: bool,
) -> Result<(), String> {
    use phux_protocol::wire::frame::{ExitPolicy, LaunchMode};
    if placed || on_exit != ExitPolicy::Retain || mode != LaunchMode::Immediate {
        return Err("processes require immediate launch, retention and no placement".into());
    }
    let launch = launch.ok_or("missing process launch")?;
    launch.validate_process()?;
    if first {
        validate_cwd(launch)?;
    }
    Ok(())
}

fn validate_cwd(launch: &phux_protocol::wire::frame::LaunchSpec) -> Result<(), String> {
    if let Some(cwd) = &launch.cwd {
        let cwd = std::path::Path::new(cwd);
        if !cwd.is_absolute()
            || !cwd.is_dir()
            || rustix::fs::access(cwd, rustix::fs::Access::EXEC_OK).is_err()
        {
            return Err("cwd must be an absolute enterable directory on the executing host".into());
        }
    }
    Ok(())
}

const fn core_placement(
    placement: &phux_protocol::wire::frame::CreatePlacement,
) -> phux_core::CreatePlacement {
    use phux_protocol::wire::frame::{CreatePlacement, SplitDirection};
    match placement {
        CreatePlacement::NewGroup => phux_core::CreatePlacement::NewGroup,
        CreatePlacement::Beside {
            entry,
            resource,
            instance,
            activation,
            dir,
            ratio,
        } => phux_core::CreatePlacement::Beside {
            entry: *entry,
            resource: ow::core_resource_key(resource),
            instance: phux_core::InstanceId::from_bytes(*instance.as_bytes()),
            activation: ow::core_activation_id(*activation),
            dir: match dir {
                SplitDirection::Horizontal => phux_core::SplitDir::Horizontal,
                SplitDirection::Vertical => phux_core::SplitDir::Vertical,
            },
            ratio: *ratio,
        },
    }
}
