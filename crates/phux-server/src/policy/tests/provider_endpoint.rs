// `AGENT_SESSION_ENDPOINT` hands out a credential with full control of the
// provider's server, reached through a forward (`docs/security.md`). Its
// gate is `INPUT` on the session's parent Terminal and on the server: no
// grant reaches it that could not already type into the pane and open a
// forward.

fn endpoint_of(child: &WireResourceId) -> Command {
    Command::AgentSessionEndpoint {
        agent_session_id: child.clone(),
    }
}

/// The scope-table row: `INPUT` on the parent and on the server, as a
/// forward needs. The Terminal, its Group, the host, or the child alone is
/// not enough.
fn endpoint_row(
    command: impl Fn(Command) -> FrameKind,
    child: &WireResourceId,
    ta: &str,
    ga: &str,
    tc: &str,
) -> Row {
    let input = |selector: &str| format!("input@{selector}");
    row(
        command(endpoint_of(child)),
        &[
            &[&input("global")],
            &[&input(ta), &input("global")],
        ],
        &[
            &[&input(ta)],
            &[&input(ga)],
            &[&input("host")],
            &[&input(tc)],
            &["observe,bind@global"],
        ],
    )
}

fn forward_open() -> Command {
    Command::Forward {
        op: phux_protocol::forward::ForwardOp::Open {
            addr: "localhost".to_owned(),
            port: 4096,
        },
    }
}

fn input_on(terminal: &WireResourceId) -> Command {
    Command::RouteInput {
        terminal_id: terminal.clone(),
        event: InputEvent::Focus(FocusEvent::Gained),
    }
}
