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

/// Whatever the grant, the endpoint is admitted only when both a forward
/// and input to the parent pane are.
#[test]
fn an_endpoint_needs_both_a_forward_and_input_on_the_parent() {
    let mut world = world();
    let child = agent_child(&mut world);
    let alpha = world.alpha.clone();
    let ta = format!("terminal:{}", local_id(&alpha));
    let tc = format!("terminal:{}", local_id(&child));
    let ga = format!("group:{}", world.alpha_group);
    let grants: Vec<Vec<String>> = vec![
        vec!["input@global".to_owned()],
        vec![crate::workload::PAIRED_DEVICE_SCOPE.to_owned()],
        vec![crate::workload::LEGACY_PAIRED_DEVICE_SCOPE.to_owned()],
        vec!["*@global".to_owned()],
        vec![format!("input@{ta}")],
        vec![format!("input@{tc}")],
        vec![format!("input@{ga}")],
        vec!["observe,input@host".to_owned()],
        vec!["inventory,observe,bind@global".to_owned()],
        vec![format!("input@{ta}"), "inventory@global".to_owned()],
    ];
    let mut admitted = 0;
    for scopes in &grants {
        let scopes: Vec<&str> = scopes.iter().map(String::as_str).collect();
        let grant = scoped(&scopes);
        let endpoint = admits_command(&world, &grant, endpoint_of(&child));
        let both = admits_command(&world, &grant, forward_open())
            && admits_command(&world, &grant, input_on(&alpha));
        assert_eq!(endpoint, both, "{scopes:?}");
        admitted += usize::from(endpoint);
    }
    assert_eq!(admitted, 4, "Global input, both pairing ceilings, and `*`");
}

/// A person's paired device (`phux host add`, `phux pair`) holds `INPUT` on
/// Global, which is what admits a forward, so it may ask; a phone narrowed
/// to its host's Terminals may not.
#[test]
fn a_paired_device_asks_as_its_forward_grant_allows() {
    let mut world = world();
    let child = agent_child(&mut world);
    let paired = scoped(&[crate::workload::PAIRED_DEVICE_SCOPE]);
    assert!(admits_command(&world, &paired, forward_open()));
    assert!(admits_command(&world, &paired, endpoint_of(&child)));
    let narrowed = scoped(&["inventory,observe,bind,input@host"]);
    assert!(!admits_command(&world, &narrowed, forward_open()));
    assert!(!admits_command(&world, &narrowed, endpoint_of(&child)));
}

/// A satellite agent session has no local parent to judge: refused, even
/// for `*@global`. The owner socket is not limited here.
#[test]
fn a_satellite_session_fails_closed_and_the_owner_is_admitted() {
    let mut world = world();
    let child = agent_child(&mut world);
    let satellite = WireResourceId::satellite("devbox", 9);
    assert!(!admits_command(&world, &scoped(&["*@global"]), endpoint_of(&satellite)));
    assert!(admits_command(&world, &ConnectionGrant::owner(), endpoint_of(&child)));
}
