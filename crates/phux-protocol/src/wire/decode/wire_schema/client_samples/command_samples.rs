/// A stable index per `Command` variant. Exhaustive: a new variant is a
/// compile error here until it gets an index, then a sample below.
const fn command_variant(command: &Command) -> usize {
    match command {
        Command::AttachResource { .. } => 0,
        Command::DetachResource { .. } => 1,
        Command::KillResource { .. } => 2,
        Command::GetState { .. } => 3,
        Command::GetScreen { .. } => 4,
        Command::RouteInput { .. } => 5,
        Command::ApplyInput { .. } => 6,
        Command::KillResources { .. } => 7,
        Command::CloseTabResources { .. } => 8,
        Command::GetTerminalState { .. } => 9,
        Command::Upgrade => 10,
        Command::AcquireInput { .. } => 11,
        Command::ReleaseInput { .. } => 12,
        Command::SignalTerminal { .. } => 13,
        Command::PutFile { .. } => 14,
        Command::ReportAsked { .. } => 15,
        Command::GetOrganization { .. } => 16,
        Command::SessionCreate { .. } => 17,
        Command::SessionRename { .. } => 18,
        Command::SessionDelete { .. } => 19,
        Command::ResourceCreate { .. } => 20,
        Command::ResourceMove { .. } => 21,
        Command::ResourceRename { .. } => 22,
        Command::ResourceTerminate { .. } => 23,
        Command::ResourceRemove { .. } => 24,
        Command::ResourceRelaunch { .. } => 25,
        Command::OrganizationUndo { .. } => 26,
        Command::ArrangementGet { .. } => 27,
        Command::ArrangementReplace { .. } => 28,
        Command::SessionKill { .. } => 29,
        Command::NativeAgent { .. } => 30,
        Command::Checkout { .. } => 31,
        Command::PublishResourceState { .. } => 32,
        Command::SendDocumentInput { .. } => 33,
        Command::Mirror { .. } => 34,
        Command::ArrangementLock { .. } => 35,
        Command::HostChecklist => 36,
        Command::Forward { .. } => 37,
        Command::Credentials { .. } => 38,
        Command::OpenUrl { .. } => 39,
        Command::SessionEnsure { .. } => 40,
        Command::Share { .. } => 41,
        Command::AgentSessionEndpoint { .. } => 42,
        Command::Clipboard { .. } => 43,
        Command::HoldClose { .. } => 44,
        Command::ReopenClosed { .. } => 45,
        Command::ProcessStop { .. } => 46,
        Command::Search { .. } => 47,
    }
}

const COMMAND_VARIANTS: usize = 48;

/// One sample per organization command, each on its row.
#[allow(
    clippy::too_many_lines,
    reason = "one sample per organization command, kept as one flat table"
)]
fn org_command_samples() -> Vec<Command> {
    use crate::ids::{ActivationId, ArrangementKey, Revision, ServerInstance};
    use crate::wire::frame::{
        ArrangementDoc, ExitPolicy, LaunchMode, LiveTarget, OrgFilter, SessionLifetime,
        TerminateMode,
    };
    let rev = Revision::new(1);
    let arrangement = ArrangementKey::new([6; 16]).unwrap();
    vec![
        Command::GetOrganization {
            filter: OrgFilter::All,
            page_size: 0,
            cursor: None,
        },
        Command::SessionCreate {
            operation: operation(),
            name: "work".to_owned(),
            lifetime: SessionLifetime::Persistent,
            attrs: Vec::new(),
            launch: None,
        },
        Command::SessionEnsure {
            operation: operation(),
            name: "work".to_owned(),
            lifetime: SessionLifetime::Persistent,
            attrs: Vec::new(),
            launch: None,
        },
        Command::SessionRename {
            operation: operation(),
            session: session_key(),
            name: "play".to_owned(),
        },
        Command::SessionDelete {
            operation: operation(),
            session: session_key(),
        },
        Command::SessionKill {
            operation: operation(),
            session: session_key(),
        },
        Command::ResourceCreate {
            placement: None,
            operation: operation(),
            session: session_key(),
            kind: ResourceKind::Terminal,
            launch: None,
            name: None,
            on_exit: ExitPolicy::Remove,
            launch_mode: LaunchMode::Immediate,
            retain_secs: None,
        },
        Command::ResourceCreate {
            operation: operation(),
            session: session_key(),
            kind: ResourceKind::Terminal,
            launch: None,
            name: None,
            on_exit: ExitPolicy::Retain,
            launch_mode: LaunchMode::Immediate,
            placement: Some(Box::new(CreatePlacement::NewGroup)),
            retain_secs: None,
        },
        Command::ResourceMove {
            operation: operation(),
            resource: resource_key(),
            from: session_key(),
            from_expected: rev,
            to: crate::ids::SessionKey::new([9; 16]).unwrap(),
            to_expected: rev,
        },
        Command::ResourceRename {
            operation: operation(),
            resource: resource_key(),
            name: Some("logs".to_owned()),
        },
        Command::ResourceTerminate {
            operation: operation(),
            target: LiveTarget {
                resource: terminal(),
                instance: ServerInstance::new([7; 16]),
                activation: ActivationId::new(1),
            },
            mode: TerminateMode::Graceful,
        },
        Command::ResourceRemove {
            operation: operation(),
            resource: resource_key(),
        },
        Command::ResourceRelaunch {
            operation: operation(),
            resource: resource_key(),
            expected: rev,
        },
        Command::ProcessStop {
            operation: operation(),
            resource: resource_key(),
            activation: ActivationId::new(3),
            instance: ServerInstance::new([7; 16]),
        },
        Command::OrganizationUndo {
            operation: operation(),
            undo: IdempotencyKey::new([8; 16]).unwrap(),
            expected: Vec::new(),
        },
        Command::ArrangementGet { arrangement },
        Command::ArrangementReplace {
            operation: operation(),
            arrangement,
            expected: rev,
            document: ArrangementDoc::default(),
            slot_tabs: false,
        },
        Command::ArrangementLock {
            operation: operation(),
            arrangement,
            group: [9; 16],
            locked: true,
        },
    ]
}

#[allow(
    clippy::too_many_lines,
    reason = "one sample per Command variant, kept as one flat table; the wire schema's round-trip test, outside `kinds`, reads it"
)]
pub(crate) fn command_samples() -> Vec<Command> {
    let focus = InputEvent::Focus(FocusEvent::Gained);
    native_command_samples()
        .into_iter()
        .chain([
            Command::attach_terminal(terminal(), None),
            Command::DetachResource {
                terminal_id: terminal(),
            },
            Command::KillResource {
                terminal_id: terminal(),
                operation_id: None,
            },
            Command::GetState {
                scope: StateScope::Server,
            },
            Command::GetScreen {
                terminal_id: terminal(),
                request_scrollback: None,
                cells: false,
                format: 0,
            },
            Command::RouteInput {
                terminal_id: terminal(),
                event: focus.clone(),
            },
            Command::ApplyInput {
                operation_id: InputOperationId::new([2; 16]).unwrap(),
                terminal_id: terminal(),
                events: vec![focus],
                quiet_ms: None,
            },
            Command::KillResources {
                ids: vec![terminal()],
                operation_id: None,
            },
            Command::GetTerminalState {
                terminal_id: terminal(),
                include_scrollback: false,
                max_scrollback_lines: 0,
            },
            Command::Upgrade,
            Command::AcquireInput {
                terminal_id: terminal(),
                mode: InputMode::Cooperative,
                ttl_ms: 0,
            },
            Command::ReleaseInput {
                terminal_id: terminal(),
            },
            Command::SignalTerminal {
                terminal_id: terminal(),
                signal: TerminalSignal::Interrupt,
                operation_id: None,
            },
            Command::PutFile {
                upload_id: upload(),
                terminal_id: terminal(),
                extension: "wav".to_owned(),
                offset: 0,
                data: bytes::Bytes::from_static(&[1]),
                final_chunk: false,
                sha256: None,
            },
            Command::Share {
                name: "notes".to_owned(),
                request: crate::share::ShareRequest::Ls {
                    prefix: String::new(),
                },
            },
            Command::AgentSessionEndpoint {
                agent_session_id: terminal(),
            },
            Command::Checkout {
                terminal_id: terminal(),
                request: crate::checkout::CheckoutRequest::Stage {
                    paths: vec!["src/main.rs".to_owned()],
                },
                contract: crate::checkout::CHECKOUT_CONTRACT,
            },
            Command::ReportAsked {
                terminal_id: terminal(),
                id: "q".to_owned(),
                question: "continue?".to_owned(),
                suggestions: Vec::new(),
                elapsed_seconds: None,
                resource: None,
            },
            Command::Credentials {
                op: crate::credentials::CredentialOp::Next {
                    provider: "mac".into(),
                },
            },
            Command::HostChecklist,
            Command::OpenUrl {
                terminal_id: terminal(),
                op: crate::open_url::OpenUrlOp::Request {
                    url: "https://phux.sh/".to_owned(),
                },
            },
            Command::OpenUrl {
                terminal_id: terminal(),
                op: crate::open_url::OpenUrlOp::Reply {
                    id: u64::MAX,
                    opened: true,
                },
            },
            Command::Clipboard {
                terminal_id: terminal(),
                op: crate::clipboard::ClipboardOp::Copy {
                    text: "copied".to_owned(),
                },
            },
            Command::Clipboard {
                terminal_id: terminal(),
                op: crate::clipboard::ClipboardOp::Paste,
            },
            Command::Clipboard {
                terminal_id: terminal(),
                op: crate::clipboard::ClipboardOp::Refuse {
                    reason: crate::clipboard::ClipboardRefusal::Disabled,
                },
            },
            Command::PublishResourceState {
                terminal_id: terminal(),
                bytes: b"{}".to_vec(),
            },
            Command::SendDocumentInput {
                terminal_id: terminal(),
                intent: crate::wire::frame::DocumentInput::Click { x: 1, y: 2 },
                control: None,
                on_behalf_of: None,
            },
            Command::Mirror {
                host: None,
                op: crate::wire::frame::MirrorOp::Start {
                    target: "display".to_owned(),
                    jpeg: false,
                },
            },
            Command::CloseTabResources {
                ids: vec![terminal()],
            },
        ])
        .chain(org_command_samples())
        .chain(forward_samples())
        .chain(pane_list_samples())
        .chain(question_samples())
        .collect()
}
