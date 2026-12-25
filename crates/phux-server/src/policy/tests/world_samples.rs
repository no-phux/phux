/// Keys of `alpha`'s records, its arrangement, and the operation that
/// created the arrangement.
struct OrgKeys {
    session: phux_protocol::ids::SessionKey,
    other_session: phux_protocol::ids::SessionKey,
    resource: phux_protocol::ids::ResourceKey,
    arrangement: phux_protocol::ids::ArrangementKey,
    operation: phux_protocol::ids::OperationId,
}

/// Commit an arrangement for `session` showing `pane`, returning the
/// arrangement's key and the operation that created it.
fn arrange(
    state: &mut ServerState,
    session: CoreSessionId,
    pane: CoreResourceId,
) -> (phux_core::ArrangementKey, phux_core::OperationId) {
    let session_key = state.registry().session_key(session).unwrap();
    let resource = state.registry().resource_key(pane).unwrap();
    let commit = state
        .commit(
            phux_core::Op::ArrangementReplace {
                owner: phux_core::ArrangementOwner::Session(session_key),
                // Every session starts with an empty arrangement at revision 1.
                expected: phux_core::Revision::FIRST,
                groups: vec![phux_core::Group { locked: false,
                    id: [9; 16],
                    name: None,
                    tree: phux_core::LayoutNode::Leaf(phux_core::EntryRef::member(
                        [8; 16], resource,
                    )),
                }],
                slot_tabs: false,
            },
            &phux_core::Actor::owner(),
        )
        .unwrap();
    let key = state
        .org()
        .session(&session_key)
        .and_then(|s| s.arrangement)
        .unwrap();
    (key, commit.applied.operation)
}

/// Two sessions, one Terminal each, with the client attached to `alpha`.
struct World {
    state: ServerState,
    alpha: WireResourceId,
    beta: WireResourceId,
    alpha_core: CoreResourceId,
    alpha_session: CoreSessionId,
    beta_session: CoreSessionId,
    alpha_group: u32,
    /// The organization keys the organization command samples name.
    org: OrgKeys,
    /// A held kill of `alpha`, pending, so a decision on it resolves.
    approval: phux_protocol::ids::ApprovalId,
}

fn world() -> World {
    let mut state = ServerState::new();
    let (alpha_session, alpha_core) = state.seed_session("alpha");
    let (beta_session, beta_core) = state.seed_session("beta");
    let alpha = state.idspace.intern_resource(alpha_core);
    let beta = state.idspace.intern_resource(beta_core);
    let alpha_group = state.idspace.intern_session(alpha_session).get();
    state.idspace.intern_session(beta_session);
    let (arrangement, operation) = arrange(&mut state, alpha_session, alpha_core);
    let org = OrgKeys {
        session: crate::org_wire::session_key(state.registry().session_key(alpha_session).unwrap())
            .unwrap(),
        other_session: crate::org_wire::session_key(
            state.registry().session_key(beta_session).unwrap(),
        )
        .unwrap(),
        resource: crate::org_wire::resource_key(state.registry().resource_key(alpha_core).unwrap())
            .unwrap(),
        arrangement: crate::org_wire::arrangement_key(arrangement).unwrap(),
        operation: crate::org_wire::operation(operation).unwrap(),
    };
    let (tx, _rx) = tokio::sync::mpsc::channel(8);
    state.attach_default_caps(CLIENT, "alpha", tx).unwrap();
    let approval = state
        .open_approval(
            ClientId(99),
            &Command::KillResource {
                terminal_id: alpha.clone(),
                operation_id: None,
            },
        )
        .unwrap()
        .id;
    World {
        state,
        alpha,
        beta,
        alpha_core,
        alpha_session,
        beta_session,
        alpha_group,
        org,
        approval,
    }
}

fn agent_child(world: &mut World) -> WireResourceId {
    let child = world
        .state
        .new_agent_session(
            world.alpha_core,
            &phux_core::resource::AgentFacet {
                provider: "claude".to_owned(),
                native_id: None,
                state: None,
            },
        )
        .unwrap();
    world.state.idspace.intern_resource(child)
}

fn session_group_id(world: &World, name: &str) -> u32 {
    world
        .state
        .sessions().find_by_name(name)
        .and_then(|session| world.state.idspace.session_wire(session))
        .unwrap()
        .get()
}

fn local_id(wire: &WireResourceId) -> u32 {
    match wire {
        WireResourceId::Local { id } | WireResourceId::Satellite { id, .. } => *id,
    }
}

fn scoped(scopes: &[&str]) -> ConnectionGrant {
    let granted = TerminalScopeSet::parse_all(scopes).unwrap();
    ConnectionGrant::scoped(granted, Some("sha256:test".to_owned())).unwrap()
}

fn admits(world: &World, grant: &ConnectionGrant, frame: &FrameKind) -> bool {
    enforce(&world.state, CLIENT, grant, Request::Frame(frame)).is_ok()
}

#[allow(
    clippy::needless_pass_by_value,
    reason = "every test builds its command inline"
)]
fn admits_command(world: &World, grant: &ConnectionGrant, command: Command) -> bool {
    enforce(&world.state, CLIENT, grant, Request::Command(&command)).is_ok()
}

fn get_screen(terminal_id: WireResourceId) -> Command {
    Command::GetScreen {
        terminal_id,
        request_scrollback: None,
        cells: false,
        format: 0,
    }
}

fn search(panes: Vec<WireResourceId>) -> Command {
    let query = phux_protocol::search::SearchQuery {
        panes,
        text: "x".to_owned(),
        exact: false,
        each: 1,
        limit: 1,
        after: None,
    };
    Command::Search { query }
}

fn attach(target: AttachTarget) -> FrameKind {
    FrameKind::Attach {
        attach_id: 1,
        target,
        viewport: ViewportInfo::new(80, 24),
        request_scrollback: false,
        scrollback_limit_lines: 0,
        role_policy: None,
    }
}

fn spawn(
    satellite: Option<&str>,
    owner_terminal: Option<WireResourceId>,
    resource: Option<SpawnResource>,
) -> FrameKind {
    FrameKind::SpawnResource {
        request_id: 1,
        group: GroupId::new(1),
        command: None,
        cwd: None,
        env: None,
        term: None,
        satellite: satellite.map(SatelliteHost::new),
        owner_terminal,
        agent_session: None,
        initial_size: None,
        resource: resource.map(Box::new),
    }
}

fn set(scope: Scope, key: &str, value: &[u8]) -> FrameKind {
    FrameKind::SetMetadata {
        request_id: 1,
        scope,
        key: key.to_owned(),
        value: value.to_vec(),
    }
}

fn share_ls() -> FrameKind {
    command(Command::Share {
        name: "notes".to_owned(),
        request: phux_protocol::share::ShareRequest::Ls {
            prefix: String::new(),
        },
    })
}

fn command(command: Command) -> FrameKind {
    FrameKind::Command {
        request_id: 1,
        command,
    }
}

fn hello() -> FrameKind {
    FrameKind::Hello {
        client_name: "matrix".to_owned(),
        protocol_major: 0,
        protocol_minor: 9,
        protocol_patch: 0,
        client_caps: ClientCapabilities::new(),
    }
}

/// A frame for every row the client can reach: the subject table's own
/// frames, plus variants of a row that table reaches with another frame.
fn samples(world: &mut World) -> Vec<FrameKind> {
    let t = world.alpha.clone();
    let variants = vec![
        attach(AttachTarget::Last),
        attach(AttachTarget::ById(WireSessionId::new(world.alpha_group))),
        FrameKind::InputKey {
            terminal_id: t.clone(),
            event: KeyEvent {
                action: KeyAction::Press,
                key: PhysicalKey::A,
                mods: ModSet::empty(),
                consumed_mods: ModSet::empty(),
                composing: false,
                text: None,
                unshifted_codepoint: None,
            },
        },
        FrameKind::InputMouse {
            terminal_id: t.clone(),
            event: MouseEvent {
                action: MouseAction::Press,
                button: MouseButton::Left,
                mods: ModSet::empty(),
                x: 1.0,
                y: 1.0,
            },
        },
        command(search(vec![t.clone()])),
        command(Command::KillResources {
            ids: vec![t.clone()],
            operation_id: None,
        }),
        command(Command::CloseTabResources {
            ids: vec![t.clone()],
        }),
        command(Command::HoldClose {
            ids: vec![t.clone()],
            grace_ms: 1_000,
            end_session: false,
        }),
        command(Command::ReopenClosed {
            ids: vec![t.clone()],
        }),
        command(Command::ReopenClosed { ids: vec![] }),
        share_ls(),
        command(Command::Checkout {
            terminal_id: t.clone(),
            request: phux_protocol::checkout::CheckoutRequest::Status,
            contract: phux_protocol::checkout::CHECKOUT_CONTRACT,
        }),
        command(Command::Forward {
            op: phux_protocol::forward::ForwardOp::Close { id: 1 },
        }),
        command(Command::PerfControl {
            op: PerfOp::TraceStart,
        }),
        command(Command::AppendResourceOutput {
            terminal_id: t.clone(),
            bytes: b"{}\n".to_vec(),
        }),
        command(Command::PublishResourceState {
            terminal_id: t,
            bytes: b"{}".to_vec(),
        }),
    ];
    let rows = rows(world).into_iter().map(|row| row.frame);
    rows.chain(variants).collect()
}


/// A `VIEWPORT_COLORS` frame (black on white).
fn viewport_colors() -> FrameKind {
    let (black, white) = (
        phux_protocol::caps::TerminalColor::default(),
        phux_protocol::caps::TerminalColor { r: 255, g: 255, b: 255 },
    );
    FrameKind::ViewportColors {
        colors: phux_protocol::caps::TerminalDefaultColors {
            foreground: black,
            background: white,
        },
    }
}
