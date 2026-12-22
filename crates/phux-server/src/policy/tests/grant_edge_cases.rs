#[test]
fn a_named_terminal_row_admits_a_child_through_its_parent() {
    let mut world = world();
    let child_wire = agent_child(&mut world);
    let parent = local_id(&world.alpha);
    let observe_parent = scoped(&[&format!("observe@terminal:{parent}")]);
    assert!(admits_command(
        &world,
        &observe_parent,
        get_screen(child_wire)
    ));
}

#[test]
fn another_uid_on_the_owner_socket_is_not_the_owner() {
    let mut stranger = peer(TransportType::UnixSocket);
    stranger.uid = stranger.uid.wrapping_add(1);
    assert!(ScopedPolicy::local().decide(&stranger, None).is_err());
    let (_dir, path, _id) = enrolled(&["*@global"]);
    assert!(paired_policy(&path).decide(&stranger, None).is_err());
}

#[test]
fn an_expired_grant_admits_nothing() {
    let world = world();
    let mut grant = scoped(&["*@global"]);
    assert!(admits_command(
        &world,
        &grant,
        get_screen(world.alpha.clone())
    ));
    grant.expires_at = Some(Timestamp::now() - jiff::SignedDuration::from_secs(1));
    assert!(!admits_command(
        &world,
        &grant,
        get_screen(world.alpha.clone())
    ));
    assert!(
        !admits(&world, &grant, &FrameKind::Ping { nonce: 1 }),
        "past its expiry the grant admits nothing, not even liveness"
    );
}

#[test]
fn viewport_resize_checks_every_subscribed_session_pane_including_unnamed_ones() {
    let mut world = world();
    let resize = FrameKind::ViewportResize {
        viewport: ViewportInfo::new(80, 24),
    };
    let one_pane = scoped(&[&format!("bind@terminal:{}", local_id(&world.alpha))]);
    assert!(
        admits(&world, &one_pane, &resize),
        "the only pane is granted"
    );
    // A second pane no client has a wire id for yet.
    let pane = world
        .state
        .add_pane_to_session(world.alpha_session)
        .expect("a pane beside alpha");
    assert!(
        admits(&world, &one_pane, &resize),
        "an unsubscribed pane is not a viewport target"
    );
    world.state.subscribe_resource(CLIENT, pane, None);
    assert!(
        !admits(&world, &one_pane, &resize),
        "an unnamed pane in the session is checked, not skipped"
    );
    let group = scoped(&[&format!("bind@group:{}", world.alpha_group)]);
    assert!(admits(&world, &group, &resize), "the Group contains it");
}

#[test]
fn viewport_resize_does_not_require_scope_for_foreign_resource_subscriptions() {
    let mut world = world();
    let resize = FrameKind::ViewportResize {
        viewport: ViewportInfo::new(100, 30),
    };
    let home = scoped(&[&format!("bind@group:{}", world.alpha_group)]);
    let foreign = world.state.idspace.resource_from_wire(&world.beta).unwrap();
    world.state.subscribe_resource(CLIENT, foreign, None);
    assert!(
        admits(&world, &home, &resize),
        "a home-session vote cannot resize a foreign resource subscription"
    );
    let foreign_only = scoped(&[&format!("bind@terminal:{}", local_id(&world.beta))]);
    assert!(
        !admits(&world, &foreign_only, &resize),
        "the actual home-session targets still require authorization"
    );
}

#[test]
fn append_to_a_satellite_child_fails_closed() {
    let world = world();
    let append = Command::AppendResourceOutput {
        terminal_id: WireResourceId::satellite("h", 3),
        bytes: b"{}\n".to_vec(),
    };
    for scopes in [["*@global"], ["*@host:h"]] {
        assert!(!admits_command(&world, &scoped(&scopes), append.clone()));
    }
}

#[test]
fn a_full_64_grant_ceiling_loads_and_admits_as_one_clause_per_grant() {
    let mut scopes = vec!["*@global".to_owned()];
    scopes.extend((0..63).map(|n| format!("observe@host:h{n}")));
    assert!(crate::workload::validate_scopes(&scopes).is_ok());
    let ceiling = TerminalScopeSet::parse_all(&scopes).unwrap();
    let grant = ConnectionGrant::scoped(ceiling, None).unwrap();
    let Authority::Scoped { effective, .. } = &grant.authority else {
        panic!("a scoped grant");
    };
    assert_eq!(effective.clauses().len(), 64);
    scopes.push("observe@host:h63".to_owned());
    assert!(
        crate::workload::validate_scopes(&scopes).is_err(),
        "65 selectors exceed the set"
    );
}

#[test]
fn persisted_ceilings_refuse_ids_that_restart_with_the_server() {
    use crate::workload::{WorkloadError, validate_scopes};
    for scope in [
        "observe@group:1",
        "observe@terminal:3",
        "observe@terminal:h/3",
    ] {
        let scopes = ["inventory@global".to_owned(), scope.to_owned()];
        assert!(
            matches!(
                validate_scopes(&scopes),
                Err(WorkloadError::UnstableSelector { index: 2 })
            ),
            "{scope}"
        );
    }
    let session = phux_protocol::ids::SessionKey::new([0x11; 16]).unwrap();
    let resource = phux_protocol::ids::ResourceKey::new([0x22; 16]).unwrap();
    for scope in [
        "*@global".to_owned(),
        "observe@host".to_owned(),
        "observe@host:devbox".to_owned(),
        format!("observe,input@session:{session}"),
        format!("*@resource:{resource}"),
    ] {
        assert!(
            validate_scopes(std::slice::from_ref(&scope)).is_ok(),
            "{scope}"
        );
    }
    // A record key outlives the process, so a registry may hold one.
    let key = [8_u8; 4];
    let keyed = serde_json::json!({
        "version": 1,
        "credentials": [{
            "id": crate::workload::credential_id(&key),
            "public_key": hex::encode(key),
            "scopes": [format!("observe@session:{session}"), format!("input@resource:{resource}")],
            "expires_at": null,
            "revoked_at": null,
        }],
    });
    assert!(WorkloadRegistry::from_bytes(keyed.to_string().as_bytes()).is_ok());
    // A registry file holding one is malformed: the whole snapshot is.
    let key = [7_u8; 4];
    let file = serde_json::json!({
        "version": 1,
        "credentials": [{
            "id": crate::workload::credential_id(&key),
            "public_key": hex::encode(key),
            "scopes": ["observe@terminal:3"],
            "expires_at": null,
            "revoked_at": null,
        }],
    });
    assert!(WorkloadRegistry::from_bytes(file.to_string().as_bytes()).is_err());
}

#[test]
fn a_global_key_other_than_whoami_needs_observe_on_global() {
    let world = world();
    let other = FrameKind::GetMetadata {
        request_id: 1,
        scope: Scope::Global,
        key: "phux.config.reload/v1".to_owned(),
    };
    assert!(!admits(&world, &scoped(&["observe@host:x"]), &other));
    assert!(admits(&world, &scoped(&["observe@global"]), &other));
}

/// Clearing the mark lets the session end, now or with its last pane, so it
/// needs `TERMINATE` on the session, with or without panes in it.
#[test]
fn clearing_keep_empty_is_terminate_on_the_named_session() {
    let world = world();
    let clear = |name: &str| {
        set(
            Scope::Global,
            SESSION_KEEP_EMPTY_KEY,
            &encode_session_keep_empty(name, false),
        )
    };
    let on_alpha = scoped(&[&format!("terminate@group:{}", world.alpha_group)]);
    assert!(admits(&world, &on_alpha, &clear("alpha")));
    assert!(
        !admits(&world, &on_alpha, &clear("nowhere")),
        "an absent session is refused like a foreign one"
    );
    assert!(admits(&world, &scoped(&["terminate@host"]), &clear("nowhere")));
    // Deleting the key stays default-deny.
    let all = scoped(&["*@global"]);
    let delete = FrameKind::DeleteMetadata {
        request_id: 1,
        scope: Scope::Global,
        key: SESSION_KEEP_EMPTY_KEY.to_owned(),
    };
    assert!(!admits(&world, &all, &delete));
}

/// `MOVE_RESOURCE` is judged as `RESOURCE_MOVE` is. A key that may bind a pane
/// and fully control another session can't pull the pane in there, where it
/// could then type into it and end it.
#[test]
fn moving_a_terminal_needs_organize_on_it_and_on_both_sessions() {
    let world = world();
    let (from, to) = (world.org.session, world.org.other_session);
    let pane = local_id(&world.alpha);
    let moving = |terminal: &WireResourceId| FrameKind::MoveResource {
        request_id: 1,
        terminal: terminal.clone(),
        owner_terminal: world.beta.clone(),
    };
    let pull = moving(&world.alpha);
    let mine = format!("*@session:{to}");
    for theirs in [
        format!("bind@terminal:{pane}"),
        format!("observe,create,bind,input,signal,terminate@session:{from}"),
        // Its session loses it, so the pane alone is not enough.
        format!("organize@terminal:{pane}"),
    ] {
        let grant = scoped(&[&theirs, &mine]);
        assert!(!admits(&world, &grant, &pull), "{theirs}");
    }
    let both = [&*format!("organize@session:{from}"), &*format!("organize@session:{to}")];
    assert!(admits(&world, &scoped(&both), &pull));
    let absent = moving(&WireResourceId::local(999));
    assert!(!admits(&world, &scoped(&both), &absent));
    // A grant on everything passes, so the handler can say what is wrong.
    assert!(admits(&world, &scoped(&["organize@global"]), &absent));
}
