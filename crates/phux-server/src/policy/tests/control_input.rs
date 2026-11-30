// -----------------------------------------------------------------------------
// Document input: control is never inherited (`docs/resource-kinds.md#authority`).
// -----------------------------------------------------------------------------

/// A pixel surface under `alpha` whose producer declared `control`.
fn document(world: &mut World, control: Option<phux_protocol::wire::frame::ControlClass>) -> WireResourceId {
    use crate::runtime::apps::document::engine::{DocumentActor, SurfaceDocument};

    let core = world
        .state
        .create_document(
            world.alpha_core,
            phux_core::LaunchSpec::Surface(phux_core::resource::SurfaceLaunch {
                target: "smoke".to_owned(),
            }),
            &phux_core::Actor::owner(),
        )
        .unwrap();
    let token = tokio_util::sync::CancellationToken::new();
    let bundle =
        DocumentActor::<SurfaceDocument>::build(world.alpha_core, "smoke", token.clone());
    let handle = match control {
        Some(class) => bundle.handle.with_companion(class),
        None => bundle.handle,
    };
    world.state.register_resource_handle(core, handle, token).unwrap();
    world.state.idspace.intern_resource(core)
}

fn input_to(document: &WireResourceId) -> Command {
    Command::SendDocumentInput {
        terminal_id: document.clone(),
        intent: phux_protocol::wire::frame::DocumentInput::Click { x: 1, y: 1 },
        control: None,
        on_behalf_of: None,
    }
}

fn resource_scope(world: &World, document: &WireResourceId) -> String {
    let core = world.state.idspace.resource_from_wire(document).unwrap();
    let key = crate::org_wire::resource_key(world.state.registry().resource_key(core).unwrap());
    format!("input@resource:{}", key.unwrap())
}

#[test]
fn document_input_needs_a_control_grant_never_a_terminal_one() {
    use phux_protocol::wire::frame::ControlClass::{Display, Page, Window};
    let mut world = world();
    let display = document(&mut world, Some(Display));
    let window = document(&mut world, Some(Window));
    let page = document(&mut world, Some(Page));
    let plain = document(&mut world, None);
    let satellite_window = WireResourceId::satellite("powerhouse-1", 5);
    let admits = |scopes: &[&str], target: &WireResourceId| {
        admits_command(&world, &scoped(scopes), input_to(target))
    };

    // Full control of every Terminal, the paired-device ceiling, and every
    // broader selector: none of it reaches a display, nor any document.
    let terminal_scope = format!("*@terminal:{}", local_id(&world.alpha));
    let group_scope = format!("*@group:{}", world.alpha_group);
    let terminal_grants: [&[&str]; 5] = [
        &[crate::workload::PAIRED_DEVICE_SCOPE],
        &["*@host"],
        &[&terminal_scope],
        &[&group_scope],
        &["*@host:powerhouse-1"],
    ];
    for target in [&display, &window, &page, &plain, &satellite_window] {
        for grant in terminal_grants {
            assert!(!admits(grant, target), "{grant:?} reached {target}");
        }
    }

    // `input@display` reaches this host's displays, not its windows, and
    // no satellite's.
    assert!(admits(&["input@display"], &display));
    assert!(!admits(&["input@display"], &window));
    assert!(!admits(&["input@display"], &satellite_window));
    assert!(!admits(&["observe@display"], &display), "the verb is INPUT");
    assert!(admits(&["input@page", "input@window"], &page));

    // A satellite form reaches only that satellite's documents.
    assert!(admits(&["input@window:powerhouse-1"], &satellite_window));
    assert!(!admits(&["input@window:other"], &satellite_window));
    assert!(!admits(&["input@window:powerhouse-1"], &window));

    // `resource:KEY` reaches exactly the document it names.
    let display_key = resource_scope(&world, &display);
    assert!(admits(&[&display_key], &display));
    assert!(!admits(&[&display_key], &window));

    // A document that controls nothing refuses every grant.
    let plain_key = resource_scope(&world, &plain);
    for grant in [&["*@global"][..], &["input@page", "input@window", "input@display"], &[&plain_key]] {
        assert!(!admits(grant, &plain), "{grant:?} reached a document with no control class");
    }

    // A relayed identity is informational: naming the owner widens nothing.
    let mut relayed = input_to(&display);
    if let Command::SendDocumentInput { on_behalf_of, .. } = &mut relayed {
        *on_behalf_of = Some(phux_protocol::wire::frame::OnBehalfOf {
            credential: "owner".to_owned(),
            name: "Rune".to_owned(),
        });
    }
    assert!(!admits_command(&world, &scoped(&[crate::workload::PAIRED_DEVICE_SCOPE]), relayed));

    // The owner socket reaches every one of them.
    for target in [&display, &window, &page, &plain, &satellite_window] {
        assert!(admits_command(&world, &ConnectionGrant::owner(), input_to(target)));
    }
}

#[test]
fn a_hub_stamps_exactly_the_satellite_classes_the_grant_names() {
    use phux_protocol::wire::frame::{ControlClass, ControlClasses};
    let mut world = world();
    let classes = |world: &mut World, scopes: &[&str]| {
        world.state.set_connection_grant(CLIENT, scoped(scopes));
        super::filter::satellite_input_classes(&world.state, CLIENT, "powerhouse-1")
    };
    let only = |class| Some(ControlClasses::EMPTY.with(class));
    assert_eq!(classes(&mut world, &["input@window:powerhouse-1"]), only(ControlClass::Window));
    assert_eq!(
        classes(&mut world, &["input@display:powerhouse-1", "input@display"]),
        only(ControlClass::Display)
    );
    assert_eq!(
        classes(&mut world, &[crate::workload::PAIRED_DEVICE_SCOPE]),
        Some(ControlClasses::EMPTY)
    );
    world.state.set_connection_grant(CLIENT, ConnectionGrant::owner());
    assert_eq!(super::filter::satellite_input_classes(&world.state, CLIENT, "powerhouse-1"), None);
}

fn mirror(host: Option<&str>, op: phux_protocol::wire::frame::MirrorOp) -> Command {
    Command::Mirror {
        host: host.map(str::to_owned),
        op,
    }
}

#[test]
fn mirrors_need_an_observe_grant_of_the_target_class() {
    use phux_protocol::wire::frame::MirrorOp::{Start, Stop, Targets};
    let world = world();
    let admits = |scopes: &[&str], command: Command| admits_command(&world, &scoped(scopes), command);
    let start = |target: &str| Start {
        target: target.to_owned(),
        jpeg: false,
    };
    // Listing shows window titles; a display target needs `display`.
    assert!(admits(&["observe@window"], mirror(None, Targets)));
    assert!(admits(&["observe@window"], mirror(None, start("firefox:Docs"))));
    assert!(!admits(&["observe@window"], mirror(None, start("display:HDMI-A-1"))));
    assert!(admits(&["observe@display"], mirror(None, start("display"))));
    assert!(!admits(&["observe@display"], mirror(None, Targets)));
    assert!(admits(
        &["observe@display"],
        mirror(None, Stop {
            target: "display".to_owned()
        })
    ));
    // A satellite's screens need a grant naming that host.
    let sat = Some("powerhouse-1");
    assert!(admits(&["observe@window:powerhouse-1"], mirror(sat, Targets)));
    assert!(!admits(&["observe@window:powerhouse-1"], mirror(None, Targets)));
    assert!(!admits(&["observe@window"], mirror(sat, Targets)));
    // No broader grant reaches a screen, and only the owner reports targets.
    for grant in [&["*@host"][..], &["*@host:powerhouse-1"], &[crate::workload::PAIRED_DEVICE_SCOPE]] {
        assert!(!admits(grant, mirror(None, Targets)));
        assert!(!admits(grant, mirror(sat, start("display"))));
    }
    let provide = Command::MirrorProvide {
        targets: "[]".to_owned(),
    };
    assert!(!admits(&["observe@window", "observe@display"], provide));
}

/// The `MIRROR` rows: only a control grant (`mirrors_need_...` above)
/// reaches them, so the table sees them refused. And the `FORWARD_*`
/// rows: `INPUT` on Global, or `INVENTORY` on Global for `FORWARD_LIST`, so
/// a grant scoped to the host, a session, or a Terminal is refused.
fn mirror_rows() -> Vec<Row> {
    let provide = Command::MirrorProvide {
        targets: "[]".to_owned(),
    };
    let forward = Command::Forward {
        op: phux_protocol::forward::ForwardOp::Open {
            addr: "localhost".to_owned(),
            port: 3000,
        },
    };
    let scoped: [&[&str]; 4] = [
        &["input@host"],
        &["*@group:1"],
        &["*@terminal:1"],
        &["observe,bind@global"],
    ];
    [mirror(None, phux_protocol::wire::frame::MirrorOp::Targets), provide]
        .map(|op| row(command(op), &[], &[&["*@global"]]))
        .into_iter()
        .chain([
            row(command(forward), &[&["input@global"]], &scoped),
            // Listening on the server and stopping anyone's listener are
            // input too: an observe-only or inventory grant is refused.
            row(
                command(Command::Forward {
                    op: phux_protocol::forward::ForwardOp::Listen {
                        spec: registry_spec(),
                    },
                }),
                &[&["input@global"]],
                &[&["observe@global"], &["inventory@global"], &["input@host"]],
            ),
            row(
                command(Command::Forward {
                    op: phux_protocol::forward::ForwardOp::Stop { listener: 1 },
                }),
                &[&["input@global"]],
                &[&["observe@global"], &["inventory@global"], &["input@host"]],
            ),
            row(
                command(Command::Forward {
                    op: phux_protocol::forward::ForwardOp::List,
                }),
                &[&["inventory@global"]],
                &[
                    &["inventory@host"],
                    &["*@group:1"],
                    &["*@terminal:1"],
                    &["observe,bind,input,signal@global"],
                ],
            ),
        ])
        .collect()
}

fn registry_spec() -> phux_protocol::forward::ForwardSpec {
    phux_protocol::forward::ForwardSpec {
        listen_host: "localhost".to_owned(),
        listen_port: 8080,
        host: "localhost".to_owned(),
        port: 3000,
    }
}
