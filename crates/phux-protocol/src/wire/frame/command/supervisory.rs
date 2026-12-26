//! The resource, input, and server-control [`Command`] variants.

#[cfg(doc)]
use super::{Command, CommandValue};

/// Appends the supervisory [`Command`] variants to the list being
/// built and hands it to `$next`; see `command_enum!` in `command.rs`.
macro_rules! supervisory_commands {
    ($next:ident!($($rest:tt)*) $($done:tt)*) => {
        $next!($($rest)* $($done)*
    /// Connected-server public workflow description and nested schemas.
    /// Requires `features_ext.API_DESCRIPTION`; support is not authorization.
    DescribeApi,
    /// The macOS privacy grants the server process holds, probed without
    /// ever prompting (`docs/install.md#macos-permissions`). **Local only**:
    /// refused off the Unix socket. Answered `OkWith(Json {"executable",
    /// "responsible_path", "permissions": [{"service", "status"}]})`.
    /// Gated on
    /// [`ServerFeatureExt::PrivacyStatus`](crate::caps::ServerFeatureExt::PrivacyStatus).
    PrivacyStatus,
    /// Ephemeral 1Password exchange, gated on `features_ext.CREDENTIALS`.
    /// Requests always need an explicit approval, including on the owner socket.
    Credentials {
        /// Exact operation; secrets have redacted Debug output.
        op: crate::credentials::CredentialOp,
    },
    /// What works on this host: agent status, notifications, remote reach,
    /// file transfer, restore after restart, the agent skill, each with a
    /// status, the reason and the fix. Answered `OkWith(Json)` with the
    /// `checklist` document of `phux doctor --json`
    /// (`docs/troubleshooting.md#what-works-here`). Gated on
    /// [`ServerFeatureExt::HostChecklist`](crate::caps::ServerFeatureExt::HostChecklist).
    HostChecklist,
    /// Dedicated SDK-owned `AgentSession` broker request. The wire body is
    /// length-prefixed JSON bounded by `MAX_NATIVE_PAYLOAD_BYTES`; controller
    /// requests additionally require exclusive binding proof and generation.
    NativeAgent {
        /// Exact typed native launch, control, or controller operation.
        request: crate::native_agent::NativeRequestPayload,
    },
    /// Subscribe to one resource's content stream: a fresh
    /// bootstrap generation, then `RESOURCE_OUTPUT`. Does not resize.
    /// Re-attaching replaces the generation. The verb a federation hub relays
    /// for two-hop attach. Construct with
    /// [`Self::attach_terminal`] or [`Self::attach_agent_session`]; the fields
    /// below are the unchanged wire shape.
    AttachResource {
        /// The resource whose content stream to subscribe to.
        terminal_id: ResourceId,
        /// Attach intent, one trailing byte; `None`
        /// writes nothing unless a cursor follows, in which case the canonical
        /// `{ PRIMARY, NEVER }` byte occupies the role slot. Send a non-default
        /// policy only to a server advertising `ATTACH_ROLES`.
        role_policy: Option<super::RolePolicy>,
        /// Last committed agent record. Send only when the server advertises
        /// `AgentStreamResume`; Terminal resources reject a cursor.
        agent_after_seq: Option<u64>,
        /// The size to capture a Terminal's first screen at, applied as a
        /// `RESIZE_TERMINAL` would be. Trailing: `None` writes nothing, so
        /// the bytes are those of a build without it. Send only to a server
        /// advertising `features_ext2.ATTACH_SIZE`; an older one skips it.
        size: Option<super::AttachSize>,
    },
    /// Drop the caller's output and event subscriptions on `terminal_id`.
    /// Idempotent, so it never races a natural close into an
    /// error.
    DetachResource {
        /// The Terminal whose subscriptions to drop.
        terminal_id: ResourceId,
    },
    /// Terminate `terminal_id`; `RESOURCE_CLOSED` follows asynchronously.
    KillResource {
        /// The Terminal to terminate.
        terminal_id: ResourceId,
        /// Idempotency key (`docs/protocol.md`), a trailing `bytes16`
        /// read only when bytes remain; a repeat answers the first result.
        /// Send only to a server advertising
        /// [`ServerFeature::KeyedSignal`](crate::caps::ServerFeature::KeyedSignal).
        operation_id: Option<crate::ids::IdempotencyKey>,
    },
    /// Snapshot server state in `scope`; answered `OkWith(State)`.
    GetState {
        /// What to snapshot.
        scope: StateScope,
    },
    /// Read the current screen as a JSON `phux_core::ScreenState` with no
    /// side effects; answered `OkWith(Json)`.
    GetScreen {
        /// The Terminal whose screen to project.
        terminal_id: ResourceId,
        /// Scrollback: `None` viewport only, `Some(0)` all retained rows,
        /// `Some(n)` the latest `n`. Trailing presence byte + `u32`.
        request_scrollback: Option<u32>,
        /// Include per-cell semantic marks and styles (`cells[]`). Trailing
        /// `bool`; absent decodes as `false`.
        cells: bool,
        /// Rendering for `ScreenState.rendered`: low 6 bits select
        /// ([`GET_SCREEN_FORMAT_SELECTOR_MASK`]; `0` none, `1` HTML, `2` VT,
        /// others refused `UNSUPPORTED`), high bit
        /// ([`GET_SCREEN_FORMAT_UNWRAP`]) joins soft-wrapped rows, and
        /// [`GET_SCREEN_SINCE_AGENT`] keeps only the current agent's rows.
        /// Trailing `u8`; absent decodes as `0`. An older peer ignores it,
        /// which the client detects from an absent `rendered`.
        format: u8,
    },
    /// Find text in what Terminals hold; answered `OkWith(Json)` with a
    /// [`SearchPage`](crate::search::SearchPage).
    Search {
        /// What, and where.
        query: crate::search::SearchQuery,
    },
    /// Deliver an input `event` to `terminal_id` without attaching or
    /// resizing.
    RouteInput {
        /// The Terminal to deliver the input to.
        terminal_id: ResourceId,
        /// The structured input event (key/mouse/focus/paste).
        event: InputEvent,
    },
    /// Atomically validate, encode, write, and acknowledge an ordered input
    /// batch. Retries with the same operation id and payload are idempotent.
    ApplyInput {
        /// Non-zero client-generated operation identifier.
        operation_id: InputOperationId,
        /// The Terminal to receive the complete batch.
        terminal_id: ResourceId,
        /// Ordered structured input events.
        events: Vec<InputEvent>,
        /// Write only if no attached client has typed into the Terminal for
        /// this many milliseconds and no typed line is left unsubmitted, else
        /// refuse `PRECONDITION_FAILED` with nothing written. Trailing `u32`,
        /// absent when `None`; gated on `features_ext2.QUIET_INPUT`, since an
        /// older server ignores it and writes at once.
        quiet_ms: Option<u32>,
    },
    /// Terminate every Terminal in `ids` in one acquisition of the server's
    /// state lock, so no command observes a half-killed group.
    /// Unknown ids are skipped. Emptying a persistent session keeps it.
    KillResources {
        /// The Terminals to terminate.
        ids: Vec<ResourceId>,
        /// Idempotency key of the whole batch, trailing like
        /// [`Command::KillResource::operation_id`].
        operation_id: Option<crate::ids::IdempotencyKey>,
    },
    /// Force-detach every client attached to `session`, or every attached
    /// client when `None`; answered `OkWith(Json(count))`.
    DetachClients {
        /// Target session by name, or `None` to detach every attached client.
        session: Option<String>,
    },
    /// Snapshot a Terminal's full state (grid, scrollback, shell metadata,
    /// cursor, sequence) as JSON; answered `OkWith(Json)`.
    GetTerminalState {
        /// The Terminal whose state to snapshot.
        terminal_id: ResourceId,
        /// Whether to include scrollback lines above the viewport.
        /// When `false`, only the viewport is returned.
        include_scrollback: bool,
        /// Maximum number of scrollback lines to return. Ignored if
        /// `include_scrollback` is `false`.
        max_scrollback_lines: u16,
    },
    /// Subscribe to one pane's semantic events without attaching.
    /// Re-subscribing replaces the filter; teardown is implicit on detach.
    SubscribeResourceEvents {
        /// The Terminal (pane) whose events the client subscribes to.
        terminal_id: ResourceId,
        /// Event type filter: which semantic events to forward.
        /// Empty vector = all event types.
        event_types: Vec<ResourceEventType>,
    },
    /// Graceful in-place re-exec that keeps live PTYs.
    Upgrade,
    /// Stop the server with a clean exit, so a supervisor keeps it stopped.
    /// **Local only**: refused off the Unix socket. A client MUST
    /// see [`ServerFeature::Shutdown`](crate::caps::ServerFeature::Shutdown)
    /// first: a 1.x server without it answers `UNSUPPORTED` and keeps
    /// running.
    Shutdown,
    /// Take an exclusive input lease on `terminal_id`: only the
    /// holder's input reaches the PTY; others are acked and dropped.
    AcquireInput {
        /// The Terminal whose input authority to seize.
        terminal_id: ResourceId,
        /// Cooperative (grant only if free) or Seize (preempt).
        mode: InputMode,
        /// Advisory lease lifetime in milliseconds (0 = server default).
        ttl_ms: u32,
    },
    /// Release the caller's input lease on `terminal_id`; a no-op when not
    /// held.
    ReleaseInput {
        /// The Terminal whose lease to release.
        terminal_id: ResourceId,
    },
    /// Deliver `signal` to the process group inside `terminal_id`.
    SignalTerminal {
        /// The Terminal whose process group to signal.
        terminal_id: ResourceId,
        /// The signal to deliver.
        signal: TerminalSignal,
        /// Idempotency key of this signal, trailing like
        /// [`Command::KillResource::operation_id`]: a repeat answers the
        /// first result and delivers nothing.
        operation_id: Option<crate::ids::IdempotencyKey>,
    },
    /// One step of a TCP forward, gated on `features_ext.FORWARD_TCP`, or
    /// of ssh-agent forwarding, gated on `features_ext.FORWARD_AGENT`
    /// (`docs/ssh.md#forwarding-a-port`).
    Forward {
        /// Open, read, write, or close; or an ssh-agent offer or reply.
        op: crate::forward::ForwardOp,
    },
    /// Ask the person typing into `terminal_id` to open a link on their
    /// machine, or answer such a request; gated on `features_ext.OPEN_URL`
    /// (`docs/ssh.md#opening-links`).
    OpenUrl {
        /// The Terminal the request comes from.
        terminal_id: ResourceId,
        /// The request, or its answer.
        op: crate::open_url::OpenUrlOp,
    },
    /// Copy to or paste from the clipboard of the person typing into
    /// `terminal_id`, or refuse such a paste; gated on
    /// `features_ext2.CLIPBOARD` (`crate::clipboard`).
    Clipboard {
        /// The Terminal the request comes from.
        terminal_id: ResourceId,
        /// The request, or a refusal.
        op: crate::clipboard::ClipboardOp,
    },
    /// Report that an agent in `terminal_id` is blocked on a question;
    /// the server emits [`AgentEvent::Asked`]. An empty question
    /// with an id withdraws the question reported under that id, and does
    /// nothing when the pane no longer holds it.
    ReportAsked {
        /// The Terminal/pane that owns the blocked agent.
        terminal_id: ResourceId,
        /// Stable question id for answer correlation.
        id: String,
        /// Human-facing question text.
        question: String,
        /// Suggested answers, in display order.
        suggestions: Vec<String>,
        /// Optional seconds the agent has already been waiting.
        elapsed_seconds: Option<u64>,
        /// A document resource (normally a `pixel_surface` under the pane) the
        /// person should open to answer; `None` for a plain question.
        resource: Option<ResourceId>,
    },
    /// Feed hook-sourced lifecycle evidence into the pane's detector without
    /// writing `phux.agent/v1` or disabling subsequent screen derivation.
    ReportAgentState {
        /// Pane whose detected occupant produced the hook.
        terminal_id: ResourceId,
        /// Immediate lifecycle evidence.
        state: ReportedAgentState,
    },
    /// Read in-process performance telemetry as a JSON
    /// `phux_perf::PerfReport`; metric names are not a wire contract.
    GetPerf {
        /// Zero every metric after snapshotting it, so the next report
        /// covers only what happened since.
        reset: bool,
    },
    /// Drive the server's developer telemetry: start or stop a span trace,
    /// or switch heap accounting. Answered `OkWith(Json)`; a stopped trace
    /// is written to the server's state directory and the reply names the
    /// file. Gated on
    /// [`ServerFeatureExt::PerfControl`](crate::caps::ServerFeatureExt::PerfControl).
    PerfControl {
        /// What to do.
        op: PerfOp,
    },
    /// Transcribe a completed upload and paste the text (without submitting)
    /// into a Terminal; answered `OkWith(Json { text, pasted, duration_ms })`.
    Transcribe {
        /// The finished upload (its final `PUT_FILE` chunk was acknowledged).
        upload_id: FileUploadId,
        /// The Terminal to paste the transcript into.
        terminal_id: ResourceId,
    },
    /// Append complete codec records to a producer-fed resource's output
    /// (`docs/protocol.md#commands-events-resources`), at most
    /// [`MAX_APPEND_BYTES`](super::MAX_APPEND_BYTES). Refused with
    /// [`ErrorCode::WrongResourceKind`], [`ErrorCode::NotProducer`],
    /// [`ErrorCode::RecordInvalid`] (nothing appended), or
    /// [`ErrorCode::Overflow`] (retry after backoff).
    AppendResourceOutput {
        /// The producer-fed resource to append to.
        terminal_id: ResourceId,
        /// One or more complete records under the resource's codec.
        bytes: Vec<u8>,
    },
    /// Replace a state-replicated resource's whole state with one document
    /// under its codec, e.g. an `AccessibilityTree` snapshot as JSON, at
    /// most [`MAX_PUBLISH_BYTES`](super::MAX_PUBLISH_BYTES). Viewers get the
    /// newest state; a slow viewer skips intermediate ones. Refused with
    /// [`ErrorCode::WrongResourceKind`], [`ErrorCode::NotProducer`] or
    /// [`ErrorCode::RecordInvalid`] (nothing published). Serves
    /// `AccessibilityTree`, `PixelSurface` and `Document`. The method has no
    /// gate of its own: a client checks the bit of the kind it publishes to,
    /// [`ServerFeatureExt::AccessibilityTree`](crate::caps::ServerFeatureExt::AccessibilityTree),
    /// [`ServerFeatureExt::PixelSurface`](crate::caps::ServerFeatureExt::PixelSurface)
    /// or [`ServerFeatureExt::TypedDocument`](crate::caps::ServerFeatureExt::TypedDocument).
    PublishResourceState {
        /// The producer-fed resource whose state this replaces.
        terminal_id: ResourceId,
        /// One complete document under the resource's codec.
        bytes: Vec<u8>,
    },
    /// Relay one typed input intent to the connection producing a document
    /// resource, as an unjournaled `document_input` event. Refused with
    /// [`ErrorCode::WrongResourceKind`] for a non-document, and
    /// [`ErrorCode::NotProducer`] when no producer is connected. The owner
    /// socket, or a grant naming the document's control class
    /// (`docs/resource-kinds.md#authority`).
    SendDocumentInput {
        /// The document (a page's tree or surface) whose producer acts.
        terminal_id: ResourceId,
        /// What to do.
        intent: super::DocumentInput,
        /// The classes a relaying hub authorized (a trailing byte, absent =
        /// no restriction): a document of another class refuses the input.
        /// Only ever narrows what the receiver's own policy admits.
        control: Option<super::ControlClasses>,
        /// Who a relaying hub sends it for, after the class byte (absent =
        /// the connection itself). Shown and logged, never authorized by.
        on_behalf_of: Option<super::OnBehalfOf>,
    },
    /// A host's screen mirrors: list what it can mirror, start or stop one
    /// in its `mirror-<target>` session, on this server or the named
    /// satellite (`docs/resource-kinds.md#standing-mirrors`). Gated on
    /// [`ServerFeatureExt::Mirrors`](crate::caps::ServerFeatureExt::Mirrors).
    Mirror {
        /// A satellite of the serving hub whose screens are meant; `None`
        /// for the serving server's own.
        host: Option<String>,
        /// What to do.
        op: super::MirrorOp,
    },
    /// From the runner Rune keeps on macOS (`phux agent surface
    /// standing`), owner socket only: this host's capture targets as the
    /// JSON array `MIRROR` `Targets` answers with. Answered
    /// `OkWith(Json {"mirrors": [{"session", "args"}]})`, the mirrors to
    /// run. Gated on `MIRRORS`.
    MirrorProvide {
        /// The targets, a JSON array.
        targets: String,
    },
    /// Kill one resource only if every precondition holds, checked and
    /// applied atomically (`docs/protocol.md`); otherwise
    /// `PRECONDITION_FAILED`. Gated on
    /// [`ServerFeature::ConditionalKill`](crate::caps::ServerFeature::ConditionalKill).
    KillResourceIf {
        /// The resource to terminate.
        terminal_id: ResourceId,
        /// What must hold for the kill to proceed.
        precondition: KillPrecondition,
        /// Idempotency key of this kill, trailing after the condition bits
        /// like [`Command::KillResource::operation_id`].
        operation_id: Option<crate::ids::IdempotencyKey>,
    },
    /// Open a listener for one remote attach (`docs/remote.md#attaching-over-ssh`,
    /// ADR-0120) that admits only a token minted for it and closes after
    /// `linger_secs` idle. **Local only**: refused off the Unix socket.
    /// Answered `OkWith(Json)` with port, cert fingerprint, token, and
    /// linger. Gated on
    /// [`ServerFeature::OpenListener`](crate::caps::ServerFeature::OpenListener).
    OpenListener {
        /// The transport to listen on.
        transport: ListenerTransport,
        /// Inclusive port range to bind from, or `None` for any free port.
        /// Encoded as two `u16`s, with `0, 0` meaning `None`.
        port_range: Option<(u16, u16)>,
        /// Seconds the listener stays open with no connection through it;
        /// `0` asks for the server default.
        linger_secs: u32,
    },
    /// [`Self::KillResources`] without a key or an answer from satellites. A
    /// server from before both kept an emptied persistent session deletes it
    /// for `KILL_RESOURCES` only (`docs/organization.md#close-intents`). Gated on
    /// [`ServerFeature::CloseTabResources`](crate::caps::ServerFeature::CloseTabResources).
    CloseTabResources {
        /// The Terminals to terminate.
        ids: Vec<ResourceId>,
    },
    /// Undo Close: take Terminals out of their session's layout but keep
    /// them running for `grace_ms` (capped at ten minutes), then close them
    /// as [`Self::CloseTabResources`] would; with `end_session`, their
    /// session is killed then instead, which needs `TERMINATE` on it. Gated
    /// on `features_ext2.UNDO_CLOSE`.
    HoldClose {
        /// The Terminals, all in one session.
        ids: Vec<ResourceId>,
        /// How long they wait to be reopened; `0` closes them now.
        grace_ms: u32,
        /// They are a whole session, which closes with them.
        end_session: bool,
    },
    /// Put held Terminals back where they stood and keep them; none names
    /// the newest close. Answered `OkWith(ResourceId)` with one to show.
    ReopenClosed {
        /// The held Terminals, or none.
        ids: Vec<ResourceId>,
    },
        );
    };
}
