use super::binding::NativeBinding;
use super::controller::{denied, json, refusal};
use crate::runtime::apps::terminal::launch as terminal_launch;
use crate::runtime::commands::CommandContext;
use crate::runtime::commands::terminal;
use crate::state::SharedState;
use phux_agent_session::session::AgentSessionActor;
use phux_protocol::ids::ResourceId;
use phux_protocol::native_agent::NativeCapabilities;
use phux_protocol::native_agent::NativeRequest;
use phux_protocol::native_agent::NativeRequestPayload;
use phux_protocol::native_agent::NativeView;
use phux_protocol::native_agent::SpawnNativeAgent;
use phux_protocol::native_agent::SpawnedNativeAgent;
use phux_protocol::native_agent::validate_payload;
use phux_protocol::native_agent::{NATIVE_HOST_SPEC_ENV, is_reserved_native_env};
use phux_protocol::wire::frame::AgentEvent;
use phux_protocol::wire::frame::CommandResult;
use phux_protocol::wire::frame::ErrorCode;
use std::collections::BTreeMap;
use std::collections::VecDeque;
use std::sync::Arc;
use tokio::sync::Notify;

/// An explicit saved native recipe uses the same transaction as new native
/// launches, while preserving the ordinary relaunch receipt/operation.
pub(super) fn spawn_relaunch(
    ctx: &CommandContext,
    spec: SpawnNativeAgent,
    operation: phux_protocol::ids::OperationId,
) -> CommandResult {
    let request = match NativeRequestPayload::new(NativeRequest::Spawn { spec }) {
        Ok(request) => request,
        Err(message) => return refusal(message),
    };
    let command = phux_protocol::wire::frame::Command::NativeAgent { request };
    if !matches!(
        ctx.state
            .with(|s| crate::policy::authorize_command(s, ctx.client_id, &command)),
        Ok(crate::policy::Admission::Run)
    ) {
        return denied("native relaunch requires Create+Bind on the exact organization session");
    }
    let phux_protocol::wire::frame::Command::NativeAgent { request } = command else {
        return refusal("invalid native relaunch carrier");
    };
    let NativeRequest::Spawn { spec } = request.into_request() else {
        return refusal("invalid native relaunch request");
    };
    match spawn_transaction(ctx, &spec, Some(operation)) {
        Ok(_) => CommandResult::Accepted { operation },
        Err(error) => error,
    }
}

struct NativeSpawnTarget {
    session: phux_core::ids::SessionId,
    existing: Option<phux_core::ids::ResourceId>,
}

struct PreparedNativeHost {
    command: terminal_launch::LaunchCommand,
    launch: phux_core::TerminalLaunch,
    recipe: SpawnNativeAgent,
    public_spec: String,
}

struct NativeSpawnResources {
    parent: phux_core::ids::ResourceId,
    agent: phux_core::ids::ResourceId,
    parent_activation: crate::state::ActivationToken,
    agent_activation: crate::state::ActivationToken,
    parent_wire: ResourceId,
    agent_wire: ResourceId,
}

fn spawn_transaction(
    ctx: &CommandContext,
    spec: &SpawnNativeAgent,
    operation: Option<phux_protocol::ids::OperationId>,
) -> Result<SpawnedNativeAgent, CommandResult> {
    validate_spawn_spec(spec)?;
    let state = &ctx.state;
    let target = state.with(|s| resolve_spawn_target(s, spec))?;
    let PreparedNativeHost {
        mut command,
        launch,
        recipe,
        public_spec,
    } = prepare_native_host(state, spec)?;
    let mut random = [0_u8; 32];
    getrandom::fill(&mut random).map_err(|error| refusal(error.to_string()))?;
    let proof = hex::encode(random);
    let activation = hex::encode(&random[..16]);
    let delegation = delegate_native_host(ctx, target.session)?;
    let resources = match create_native_resources(
        ctx,
        spec,
        &target,
        launch,
        &mut command,
        &public_spec,
        operation,
    ) {
        Ok(resources) => resources,
        Err(error) => {
            crate::runtime::delegation::revoke_delegated_agent(state, &delegation.credential.id);
            return Err(error);
        }
    };
    terminal_launch::bind_native_host(
        &mut command,
        &delegation.socket_path,
        &resources.agent_wire.to_string(),
        &activation,
        &proof,
    );
    let binding = reserved_binding(
        spec,
        recipe,
        &resources,
        &activation,
        proof,
        &delegation.credential.id,
    );
    if let Err(error) = install_native_session(ctx, spec, &resources, binding, operation) {
        crate::runtime::delegation::revoke_delegated_agent(state, &delegation.credential.id);
        state.with_mut(|s| {
            s.reap_resource(resources.agent);
            if target.existing.is_some() {
                s.activation_ended(
                    resources.parent_activation,
                    phux_core::ExitOutcome::UNKNOWN,
                    true,
                );
            } else {
                s.reap_resource(resources.parent);
            }
        });
        return Err(error);
    }
    launch_native_guardian(
        ctx,
        &resources,
        command,
        operation,
        target.existing.is_some(),
        &delegation.credential.id,
    )?;
    Ok(SpawnedNativeAgent {
        parent: resources.parent_wire,
        agent: resources.agent_wire,
        activation,
    })
}

fn validate_spawn_spec(spec: &SpawnNativeAgent) -> Result<(), CommandResult> {
    validate_payload(spec).map_err(refusal)?;
    if !matches!(spec.backend.as_str(), "acp")
        || spec.provider.is_empty()
        || spec.command.first().is_none_or(String::is_empty)
    {
        return Err(refusal(
            "native backend/provider/executable is unsupported or absent",
        ));
    }
    if spec.env.keys().any(|key| is_reserved_native_env(key)) {
        return Err(refusal(
            "native launch environment cannot override private host binding",
        ));
    }
    validate_guardian_selection(spec)
}

fn validate_guardian_selection(spec: &SpawnNativeAgent) -> Result<(), CommandResult> {
    if spec.guardian.is_some() && spec.guardian_key.is_some() {
        return Err(refusal(
            "guardian wire id and organization key are mutually exclusive",
        ));
    }
    if spec.guardian_expected.is_some() && spec.guardian.is_none() && spec.guardian_key.is_none() {
        return Err(refusal(
            "an observed guardian revision requires an exact guardian target",
        ));
    }
    Ok(())
}

fn resolve_spawn_target(
    s: &crate::state::ServerState,
    spec: &SpawnNativeAgent,
) -> Result<NativeSpawnTarget, CommandResult> {
    if s.native_agents().sealed {
        return Err(CommandResult::error(
            ErrorCode::Overflow,
            "native broker upgrade cut is sealed; no guardian was created",
        ));
    }
    let session = s
        .sessions()
        .find_by_name(&spec.session)
        .ok_or_else(|| refusal("native launch requires an existing organization session"))?;
    let guardian = selected_guardian(s, spec)?;
    if let Some(guardian) = guardian {
        validate_existing_guardian(s, spec, session, guardian)?;
    }
    Ok(NativeSpawnTarget {
        session,
        existing: guardian,
    })
}

fn selected_guardian(
    s: &crate::state::ServerState,
    spec: &SpawnNativeAgent,
) -> Result<Option<phux_core::ids::ResourceId>, CommandResult> {
    if let Some(wire) = &spec.guardian {
        if !wire.is_local() {
            return Err(refusal("native insertion requires a local guardian"));
        }
        return s
            .idspace
            .resource_from_wire(wire)
            .map(Some)
            .ok_or_else(|| refusal("guardian does not exist"));
    }
    if let Some(key) = &spec.guardian_key {
        return s
            .registry()
            .resource_id(&crate::org_wire::core_resource_key(key))
            .map(Some)
            .ok_or_else(|| refusal("guardian record does not exist"));
    }
    Ok(None)
}
fn validate_existing_guardian(
    s: &crate::state::ServerState,
    spec: &SpawnNativeAgent,
    session: phux_core::ids::SessionId,
    guardian: phux_core::ids::ResourceId,
) -> Result<(), CommandResult> {
    let record = s
        .registry()
        .record(guardian)
        .ok_or_else(|| refusal("guardian record does not exist"))?;
    if record.kind != phux_core::ResourceKind::Terminal
        || s.registry().session_of(guardian) != Some(session)
    {
        return Err(refusal(
            "guardian must be a Terminal in the exact organization session",
        ));
    }
    if s.resources().handle(guardian).is_some()
        || record.activation.as_ref().is_some_and(|activation| {
            activation.state.is_current() || activation.state == phux_core::ExecState::Lost
        })
    {
        return Err(refusal(
            "guardian has a current, lost, or retained engine; no process may be replaced",
        ));
    }
    if let Some(expected) = spec.guardian_expected
        && crate::org_wire::core_revision(expected) != record.revision
    {
        return Err(CommandResult::Refused(crate::org_wire::refusal(
            &phux_core::Refusal::Conflict {
                current: record.revision,
            },
        )));
    }
    Ok(())
}

fn prepare_native_host(
    state: &SharedState,
    spec: &SpawnNativeAgent,
) -> Result<PreparedNativeHost, CommandResult> {
    let executable = state
        .with(|s| s.config().native_host_executable())
        .map_err(|error| refusal(error.to_string()))?;
    // Host-only startup carries the real local runtime configuration. The
    // portable saved recipe carries no bootstrap destination or SDK credentials.
    let startup = serde_json::to_string(spec).map_err(|error| refusal(error.to_string()))?;
    let command = terminal_launch::native_host_command(
        &executable,
        spec.cwd.as_deref(),
        &spec.env,
        (NATIVE_HOST_SPEC_ENV, &startup),
    );
    let mut recipe = spec.clone();
    recipe.guardian = None;
    recipe.guardian_key = None;
    recipe.guardian_expected = None;
    recipe.env.clear();
    let public_spec = serde_json::to_string(&recipe).map_err(|error| refusal(error.to_string()))?;
    let mut launch = terminal::launch_of(Some(&command));
    launch
        .env
        .push((NATIVE_HOST_SPEC_ENV.into(), public_spec.clone()));
    Ok(PreparedNativeHost {
        command,
        launch,
        recipe,
        public_spec,
    })
}

fn delegate_native_host(
    ctx: &CommandContext,
    session: phux_core::ids::SessionId,
) -> Result<crate::runtime::delegation::DelegatedAgent, CommandResult> {
    // Bind is mandatory. Optional model-tool verbs only narrow what the
    // original launcher actually holds; a Create+Bind launcher is sufficient.
    let delegated_verbs = ctx.state.with(|s| {
        use phux_protocol::kinds::{Verb, Verbs};
        let mut verbs = Verbs::of(&[Verb::Bind]);
        if let Some(grant) = s.connection_grant(ctx.client_id) {
            let group = crate::policy::GroupPoint::of(s, session);
            for verb in [Verb::Inventory, Verb::Observe, Verb::Input] {
                if grant.is_owner() || group.is_some_and(|group| grant.admits_session(verb, group))
                {
                    verbs = verbs.union(Verbs::of(&[verb]));
                }
            }
        }
        verbs
    });
    crate::runtime::delegation::delegate_agent(
        &ctx.state,
        ctx.client_id,
        session,
        crate::delegation::DelegationRequest {
            verbs: delegated_verbs,
            ..Default::default()
        },
        ctx.input_lane.clone(),
        &ctx.root_token,
    )
    .map_err(|error| denied(error.to_string()))
}

fn create_native_resources(
    ctx: &CommandContext,
    spec: &SpawnNativeAgent,
    target: &NativeSpawnTarget,
    launch: phux_core::TerminalLaunch,
    command: &mut terminal_launch::LaunchCommand,
    public_spec: &str,
    operation: Option<phux_protocol::ids::OperationId>,
) -> Result<NativeSpawnResources, CommandResult> {
    ctx.state.with_mut(|s| {
        let actor = s.actor_for(ctx.client_id);
        let parent = if let Some(parent) = target.existing {
            s.relaunch_native_guardian(
                parent,
                &launch,
                ctx.client_id,
                operation.as_ref().map(crate::org_wire::core_operation),
                spec.guardian_expected.map(crate::org_wire::core_revision),
            )
            .map_err(|error| CommandResult::Refused(crate::org_wire::refusal(&error)))?;
            parent
        } else {
            s.create_terminal(
                crate::state::TerminalTarget::Session(target.session),
                launch,
                phux_core::ExitPolicy::Retain,
                &actor,
            )
            .map_err(|error| CommandResult::Refused(crate::org_wire::refusal(&error)))?
            .1
        };
        let parent_activation = s
            .activation_token(parent)
            .ok_or_else(|| refusal("guardian activation is missing"))?;
        let launch = phux_core::LaunchSpec::Agent(phux_core::resource::AgentLaunch {
            provider: spec.provider.clone(),
            native_id: spec.native_id.clone(),
        });
        let agent =
            match s.create_child(parent, phux_core::NewResource::child(launch, None), &actor) {
                Ok(agent) => agent,
                Err(error) => {
                    if target.existing.is_some() {
                        s.activation_ended(
                            parent_activation,
                            phux_core::ExitOutcome::UNKNOWN,
                            true,
                        );
                    } else {
                        s.reap_resource(parent);
                    }
                    return Err(CommandResult::Refused(crate::org_wire::refusal(&error)));
                }
            };
        let parent_wire = terminal::register_pty_command(s, parent, command);
        let agent_wire = s.idspace.intern_resource(agent);
        s.metadata_set(
            &phux_protocol::wire::frame::Scope::Resource(parent_wire.clone()),
            phux_protocol::wire::frame::RESOURCE_NATIVE_LAUNCH_KEY,
            public_spec.as_bytes().to_vec(),
        );
        Ok(NativeSpawnResources {
            parent,
            agent,
            parent_activation,
            agent_activation: s
                .activation_token(agent)
                .ok_or_else(|| refusal("agent activation is missing"))?,
            parent_wire,
            agent_wire,
        })
    })
}

fn reserved_binding(
    spec: &SpawnNativeAgent,
    recipe: SpawnNativeAgent,
    resources: &NativeSpawnResources,
    activation: &str,
    proof: String,
    credential: &str,
) -> NativeBinding {
    NativeBinding {
        launch: recipe,
        agent: resources.agent_wire.clone(),
        parent: resources.parent_wire.clone(),
        activation: activation.into(),
        proof,
        credential: credential.into(),
        host_pid: None,
        generation: 0,
        view: NativeView {
            activation: activation.into(),
            backend: spec.backend.clone(),
            capabilities: NativeCapabilities::default(),
            connected: false,
            turn_id: None,
            provider_session_id: spec.native_id.clone(),
            questions: Vec::new(),
        },
        closed: false,
        closure_committed: false,
        publication_committed: 0,
        evidence_seq: 0,
        operations: BTreeMap::new(),
        pending: VecDeque::new(),
        answered: BTreeMap::new(),
        publications: VecDeque::new(),
        publication_high_water: 0,
    }
}

fn install_native_session(
    ctx: &CommandContext,
    spec: &SpawnNativeAgent,
    resources: &NativeSpawnResources,
    binding: NativeBinding,
    operation: Option<phux_protocol::ids::OperationId>,
) -> Result<(), CommandResult> {
    let state = &ctx.state;
    let token = ctx.root_token.child_token();
    let bundle = AgentSessionActor::build(
        resources.parent,
        &spec.provider,
        spec.native_id.as_deref(),
        token.clone(),
        state.with(|s| s.config().agent_log_bytes),
    );
    state.with_mut(|s| {
        s.spawn_resource_actor(
            resources.agent,
            bundle.handle.clone(),
            token,
            bundle.actor.run(),
        )
        .map_err(|error| refusal(error.to_string()))?;
        s.native_agents_mut()
            .bindings
            .insert(resources.agent_wire.clone(), binding);
        s.native_agents_mut()
            .wakes
            .insert(resources.agent_wire.clone(), Arc::new(Notify::new()));
        s.resources_mut()
            .record_spawn(resources.parent, ctx.client_id);
        s.resources_mut()
            .record_spawn(resources.agent, ctx.client_id);
        s.mark_if_viewer_session(ctx.client_id, &resources.parent_wire);
        s.mark_if_viewer_session(ctx.client_id, &resources.agent_wire);
        let announcement = crate::state::EventRecord::new(
            Some(resources.agent_wire.clone()),
            AgentEvent::ResourceSpawned {
                kind: phux_protocol::ids::ResourceKind::AgentSession,
                parent: Some(resources.parent_wire.clone()),
            },
        )
        .with_parent(Some(resources.parent_wire.clone()))
        .with_actor(Some(ctx.client_id))
        .with_operation_id(operation);
        s.record_and_fanout(announcement);
        Ok(())
    })?;
    crate::runtime::connections::spawn_resource_exit_watcher(
        state.clone(),
        resources.agent,
        resources.agent_activation,
        Some(bundle.exit_notify),
        ctx.root_token.clone(),
        None,
    );
    Ok(())
}

fn launch_native_guardian(
    ctx: &CommandContext,
    resources: &NativeSpawnResources,
    command: terminal_launch::LaunchCommand,
    operation: Option<phux_protocol::ids::OperationId>,
    reused: bool,
    credential: &str,
) -> Result<(), CommandResult> {
    let state = &ctx.state;
    tracing::debug!(target: "phux_server::native_launch", phase = "guardian_start");
    let launched = terminal::launch_pane_actor_with_failure_policy(
        state,
        resources.parent,
        resources.parent_activation,
        Some(command),
        terminal::DEFAULT_SPAWN_DIMS,
        state.with(|s| s.config().scrollback),
        &ctx.root_token,
        None,
        crate::runtime::commands::SpawnAttribution {
            actor: Some(ctx.client_id),
            operation_id: operation,
            // Keep failed startup diagnostics on the durable guardian.
            retain_secs: Some(600),
        },
        reused,
    );
    if let Err(error) = launched {
        crate::runtime::delegation::revoke_delegated_agent(state, credential);
        state.with_mut(|s| {
            s.reap_resource(resources.agent);
            if !reused {
                s.reap_resource(resources.parent);
            }
            s.native_agents_mut().bindings.remove(&resources.agent_wire);
            if let Some(wake) = s.native_agents_mut().wakes.remove(&resources.agent_wire) {
                wake.notify_waiters();
            }
        });
        return Err(refusal(error.to_string()));
    }
    Ok(())
}

pub(super) fn spawn(ctx: &CommandContext, spec: &SpawnNativeAgent) -> CommandResult {
    if spec.guardian.is_some() || spec.guardian_key.is_some() {
        let mut current = match super::integrations::admit_saved(spec) {
            Ok(current) => current,
            Err(reason) => return refusal(reason),
        };
        current.session.clone_from(&spec.session);
        current.guardian.clone_from(&spec.guardian);
        current.guardian_key = spec.guardian_key;
        current.guardian_expected = spec.guardian_expected;
        return spawn_transaction(ctx, &current, None)
            .map_or_else(|error| error, |spawned| json(&spawned));
    }
    spawn_transaction(ctx, spec, None).map_or_else(|error| error, |spawned| json(&spawned))
}
