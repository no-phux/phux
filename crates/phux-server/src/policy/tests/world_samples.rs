/// Keys of `alpha`'s records, its arrangement, and the operation that
/// created the arrangement.
struct OrgKeys {
    session: phux_protocol::ids::SessionKey,
    other_session: phux_protocol::ids::SessionKey,
    resource: phux_protocol::ids::ResourceKey,
    arrangement: phux_protocol::ids::ArrangementKey,
    operation: phux_protocol::ids::OperationId,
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
