// -----------------------------------------------------------------------------
// Document input: control is never inherited (`docs/resource-kinds.md#authority`).
// -----------------------------------------------------------------------------

fn input_to(document: &WireResourceId) -> Command {
    Command::SendDocumentInput {
        terminal_id: document.clone(),
        intent: phux_protocol::wire::frame::DocumentInput::Click { x: 1, y: 1 },
        control: None,
        on_behalf_of: None,
    }
}

fn mirror(host: Option<&str>, op: phux_protocol::wire::frame::MirrorOp) -> Command {
    Command::Mirror {
        host: host.map(str::to_owned),
        op,
    }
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
