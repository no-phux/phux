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
        Command::CloseTabResources { .. } => 24,
        Command::GetTerminalState { .. } => 9,
        Command::Upgrade => 11,
        Command::AcquireInput { .. } => 13,
        Command::ReleaseInput { .. } => 14,
        Command::SignalTerminal { .. } => 15,
        Command::PutFile { .. } => 16,
        Command::ReportAsked { .. } => 17,
        Command::GetOrganization { .. } => 25,
        Command::SessionCreate { .. } => 26,
        Command::SessionRename { .. } => 27,
        Command::SessionDelete { .. } => 29,
        Command::ResourceCreate { .. } => 30,
        Command::ResourceMove { .. } => 31,
        Command::ResourceRename { .. } => 33,
        Command::ResourceTerminate { .. } => 34,
        Command::ResourceRemove { .. } => 35,
        Command::ResourceRelaunch { .. } => 36,
        Command::OrganizationUndo { .. } => 38,
        Command::ArrangementGet { .. } => 39,
        Command::ArrangementReplace { .. } => 40,
        Command::SessionKill { .. } => 43,
        Command::NativeAgent { .. } => 44,
        Command::Checkout { .. } => 48,
        Command::PublishResourceState { .. } => 54,
        Command::SendDocumentInput { .. } => 55,
        Command::Mirror { .. } => 56,
        Command::ArrangementLock { .. } => 59,
        Command::HostChecklist => 60,
        Command::Forward { .. } => 61,
        Command::Credentials { .. } => 49,
        Command::OpenUrl { .. } => 50,
        Command::SessionEnsure { .. } => 51,
        Command::Share { .. } => 62,
        Command::AgentSessionEndpoint { .. } => 63,
        Command::Clipboard { .. } => 64,
        Command::HoldClose { .. } => 65,
        Command::ReopenClosed { .. } => 66,
        Command::ProcessStop { .. } => 67,
        Command::Search { .. } => 68,
    }
}

const COMMAND_VARIANTS: usize = 69;

/// One sample per organization command, each on its row.
#[allow(
    clippy::too_many_lines,
    reason = "one sample per organization command, kept as one flat table"
)]
fn org_command_samples() -> Vec<(Command, &'static Rule)> {
    use crate::ids::{ActivationId, ArrangementKey, Revision, ServerInstance};
    use crate::wire::frame::{
        ArrangementDoc, ExitPolicy, LaunchMode, LiveTarget, OrgFilter, SessionLifetime,
        TerminateMode,
    };
    let rev = Revision::new(1);
    let arrangement = ArrangementKey::new([6; 16]).unwrap();
    vec![
        (
            Command::GetOrganization {
                filter: OrgFilter::All,
                page_size: 0,
                cursor: None,
            },
            &C_GET_ORGANIZATION,
        ),
        (
            Command::SessionCreate {
                operation: operation(),
                name: "work".to_owned(),
                lifetime: SessionLifetime::Persistent,
                attrs: Vec::new(),
                launch: None,
            },
            &C_SESSION_CREATE,
        ),
        (
            Command::SessionEnsure {
                operation: operation(),
                name: "work".to_owned(),
                lifetime: SessionLifetime::Persistent,
                attrs: Vec::new(),
                launch: None,
            },
            &C_SESSION_CREATE,
        ),
        (
            Command::SessionRename {
                operation: operation(),
                session: session_key(),
                name: "play".to_owned(),
            },
            &C_SESSION_ORGANIZE,
        ),
        (
            Command::SessionDelete {
                operation: operation(),
                session: session_key(),
            },
            &C_SESSION_DELETE,
        ),
        (
            Command::SessionKill {
                operation: operation(),
                session: session_key(),
            },
            &C_SESSION_DELETE,
        ),
        (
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
            &C_RESOURCE_CREATE,
        ),
        (Command::ResourceCreate { operation: operation(), session: session_key(), kind: ResourceKind::Terminal, launch: None, name: None, on_exit: ExitPolicy::Retain, launch_mode: LaunchMode::Immediate, placement: Some(Box::new(CreatePlacement::NewGroup)), retain_secs: None }, &C_RESOURCE_CREATE_PLACED),
        (
            Command::ResourceMove {
                operation: operation(),
                resource: resource_key(),
                from: session_key(),
                from_expected: rev,
                to: crate::ids::SessionKey::new([9; 16]).unwrap(),
                to_expected: rev,
            },
            &C_RESOURCE_MOVE,
        ),
        (
            Command::ResourceRename {
                operation: operation(),
                resource: resource_key(),
                name: Some("logs".to_owned()),
            },
            &C_RESOURCE_RENAME,
        ),
        (
            Command::ResourceTerminate {
                operation: operation(),
                target: LiveTarget {
                    resource: terminal(),
                    instance: ServerInstance::new([7; 16]),
                    activation: ActivationId::new(1),
                },
                mode: TerminateMode::Graceful,
            },
            &C_RESOURCE_TERMINATE,
        ),
        (
            Command::ResourceRemove {
                operation: operation(),
                resource: resource_key(),
            },
            &C_RESOURCE_REMOVE,
        ),
        (
            Command::ResourceRelaunch {
                operation: operation(),
                resource: resource_key(),
                expected: rev,
            },
            &C_RESOURCE_RELAUNCH,
        ),
        (
            Command::ProcessStop {
                operation: operation(),
                resource: resource_key(),
                activation: ActivationId::new(3),
                instance: ServerInstance::new([7; 16]),
            },
            &C_PROCESS_STOP,
        ),
        (
            Command::OrganizationUndo {
                operation: operation(),
                undo: IdempotencyKey::new([8; 16]).unwrap(),
                expected: Vec::new(),
            },
            &C_ORGANIZATION_UNDO,
        ),
        (Command::ArrangementGet { arrangement }, &C_ARRANGEMENT_GET),
        (
            Command::ArrangementReplace {
                operation: operation(),
                arrangement,
                expected: rev,
                document: ArrangementDoc::default(),
                slot_tabs: false,
            },
            &C_ARRANGEMENT_REPLACE,
        ),
        (
            Command::ArrangementLock {
                operation: operation(),
                arrangement,
                group: [9; 16],
                locked: true,
            },
            &C_ARRANGEMENT_REPLACE,
        ),
    ]
}

#[allow(clippy::too_many_lines, reason = "one sample per Command variant, kept as one flat table; the wire schema's round-trip test, outside `kinds`, reads it")]
pub(crate) fn command_samples() -> Vec<(Command, &'static Rule)> {
    let focus = InputEvent::Focus(FocusEvent::Gained);
    native_command_samples().into_iter().chain([
        (
            Command::attach_terminal(terminal(), None),
            &C_ATTACH_RESOURCE,
        ),
        (
            Command::DetachResource {
                terminal_id: terminal(),
            },
            &C_DETACH_RESOURCE,
        ),
        (
            Command::KillResource {
                terminal_id: terminal(),
                operation_id: None,
            },
            &C_KILL_RESOURCE,
        ),
        (
            Command::GetState {
                scope: StateScope::Server,
            },
            &C_GET_STATE,
        ),
        (
            Command::GetScreen {
                terminal_id: terminal(),
                request_scrollback: None,
                cells: false,
                format: 0,
            },
            &C_GET_SCREEN,
        ),
        (
            Command::RouteInput {
                terminal_id: terminal(),
                event: focus.clone(),
            },
            &C_INPUT,
        ),
        (
            Command::ApplyInput {
                operation_id: InputOperationId::new([2; 16]).unwrap(),
                terminal_id: terminal(),
                events: vec![focus],
                quiet_ms: None,
            },
            &C_INPUT,
        ),
        (
            Command::KillResources {
                ids: vec![terminal()],
                operation_id: None,
            },
            &C_KILL_RESOURCES,
        ),
        (
            Command::GetTerminalState {
                terminal_id: terminal(),
                include_scrollback: false,
                max_scrollback_lines: 0,
            },
            &C_GET_TERMINAL_STATE,
        ),
        (Command::Upgrade, &C_UPGRADE),
        (
            Command::AcquireInput {
                terminal_id: terminal(),
                mode: InputMode::Cooperative,
                ttl_ms: 0,
            },
            &C_INPUT_LEASE,
        ),
        (
            Command::ReleaseInput {
                terminal_id: terminal(),
            },
            &C_INPUT_LEASE,
        ),
        (
            Command::SignalTerminal {
                terminal_id: terminal(),
                signal: TerminalSignal::Interrupt,
                operation_id: None,
            },
            &C_SIGNAL_TERMINAL,
        ),
        (
            Command::PutFile {
                upload_id: upload(),
                terminal_id: terminal(),
                extension: "wav".to_owned(),
                offset: 0,
                data: bytes::Bytes::from_static(&[1]),
                final_chunk: false,
                sha256: None,
            },
            &C_PUT_FILE,
        ),
        (
            Command::Share {
                name: "notes".to_owned(),
                request: crate::share::ShareRequest::Ls {
                    prefix: String::new(),
                },
            },
            &C_SHARE,
        ),
        (
            Command::AgentSessionEndpoint {
                agent_session_id: terminal(),
            },
            &C_AGENT_SESSION_ENDPOINT,
        ),
        (
            Command::Checkout {
                terminal_id: terminal(),
                request: crate::checkout::CheckoutRequest::Stage {
                    paths: vec!["src/main.rs".to_owned()],
                },
                contract: crate::checkout::CHECKOUT_CONTRACT,
            },
            &C_CHECKOUT,
        ),
        (
            Command::ReportAsked {
                terminal_id: terminal(),
                id: "q".to_owned(),
                question: "continue?".to_owned(),
                suggestions: Vec::new(),
                elapsed_seconds: None,
                resource: None,
            },
            &C_AGENT_REPORT,
        ),
        (Command::Credentials { op: crate::credentials::CredentialOp::Next { provider: "mac".into() } }, &C_CREDENTIALS),
        (Command::HostChecklist, &C_HOST_CHECKLIST),
        (
            Command::OpenUrl {
                terminal_id: terminal(),
                op: crate::open_url::OpenUrlOp::Request {
                    url: "https://phux.sh/".to_owned(),
                },
            },
            &C_OPEN_URL,
        ),
        (
            Command::OpenUrl {
                terminal_id: terminal(),
                op: crate::open_url::OpenUrlOp::Reply {
                    id: u64::MAX,
                    opened: true,
                },
            },
            &C_OPEN_URL,
        ),
        (
            Command::Clipboard {
                terminal_id: terminal(),
                op: crate::clipboard::ClipboardOp::Copy {
                    text: "copied".to_owned(),
                },
            },
            &C_CLIPBOARD,
        ),
        (
            Command::Clipboard {
                terminal_id: terminal(),
                op: crate::clipboard::ClipboardOp::Paste,
            },
            &C_CLIPBOARD,
        ),
        (
            Command::Clipboard {
                terminal_id: terminal(),
                op: crate::clipboard::ClipboardOp::Refuse {
                    reason: crate::clipboard::ClipboardRefusal::Disabled,
                },
            },
            &C_CLIPBOARD,
        ),
        (
            Command::PublishResourceState {
                terminal_id: terminal(),
                bytes: b"{}".to_vec(),
            },
            &C_PUBLISH_RESOURCE_STATE,
        ),
        (
            Command::SendDocumentInput {
                terminal_id: terminal(),
                intent: crate::wire::frame::DocumentInput::Click { x: 1, y: 2 },
                control: None,
                on_behalf_of: None,
            },
            &C_SEND_DOCUMENT_INPUT,
        ),
        (
            Command::Mirror {
                host: None,
                op: crate::wire::frame::MirrorOp::Start {
                    target: "display".to_owned(),
                    jpeg: false,
                },
            },
            &C_MIRROR,
        ),
        (
            Command::CloseTabResources {
                ids: vec![terminal()],
            },
            &C_CLOSE_TAB_RESOURCES,
        ),
    ])
    .chain(org_command_samples())
    .chain(forward_samples())
    .chain(pane_list_samples())
    .chain(question_samples())
    .collect()
}
