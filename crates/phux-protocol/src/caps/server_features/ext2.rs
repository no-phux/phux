//! Additive features after the full second capability word.

define_server_feature_word! {
    /// One feature in the third trailing `HELLO_OK.server_caps` word.
    #[non_exhaustive]
    ServerFeatureExt2 {
        /// All archived relaunch entry points enforce current host templates or an
        /// exact ephemeral local-owner recipe decision. Absence forbids replay.
        ArchivedLaunchAdmission = ARCHIVED_LAUNCH_ADMISSION = 0x0000_0001,
        /// Atomic, journaled current-host named session resolution
        /// (`SESSION_ENSURE`). A client MUST see the bit before sending it.
        SessionEnsure = SESSION_ENSURE = 0x0000_0002,
        /// The server is the registry of forwards' listeners: it answers
        /// `FORWARD_LISTEN`, `FORWARD_ANNOUNCE`, `FORWARD_LIST`, and
        /// `FORWARD_STOP`, and sends `forward_accepted` and `forward_stopped`
        /// (`docs/ssh.md#forwarding-a-port`). Advertised only beside
        /// `features_ext.FORWARD_TCP`; a client MUST see the bit first.
        ForwardRegistry = FORWARD_REGISTRY = 0x0000_0004,
        /// The server answers `FORWARD_OPEN_UNIX`: it connects to a Unix socket
        /// its `[forward] allow` lists. Advertised only beside
        /// `features_ext.FORWARD_TCP`; a client MUST see the bit first.
        ForwardUnix = FORWARD_UNIX = 0x0000_0008,
        /// The server answers `SHARE`: read, write, list, and remove files in a
        /// named share (`docs/share.md`). Advertised only while `[share] enabled`
        /// is true. A client MUST see the bit first.
        Share = SHARE = 0x0000_0010,
        /// The server answers `AGENT_SESSION_ENDPOINT`: the provider endpoint of
        /// one of its agent sessions (`docs/protocol-files.md#agent-provider-endpoints`).
        /// A client MUST see the bit first.
        AgentSessionEndpoint = AGENT_SESSION_ENDPOINT = 0x0000_0020,
        /// The server answers `CLIPBOARD_COPY`, `CLIPBOARD_PASTE` and
        /// `CLIPBOARD_REFUSE`: a pane reaches the clipboard of the person typing
        /// into it (`crate::clipboard`). A client MUST see the bit first.
        Clipboard = CLIPBOARD = 0x0000_0040,
        /// The server answers `HOLD_CLOSE` and `REOPEN_CLOSED`: a closed pane,
        /// tab or session keeps running for a grace and can be put back. A
        /// client MUST see the bit first.
        UndoClose = UNDO_CLOSE = 0x0000_0080,
        /// The server honors `APPLY_INPUT.quiet_ms`: it writes the batch only
        /// once no attached client is typing into the pane. A client MUST see
        /// the bit first: an older server ignores the field and writes at once.
        QuietInput = QUIET_INPUT = 0x0000_0100,
        /// The server answers `GET_SCREEN` with `GET_SCREEN_SINCE_AGENT`: only
        /// what a pane printed after its current agent registered. A client
        /// MUST see the bit first.
        ScreenSinceAgent = SCREEN_SINCE_AGENT = 0x0000_0200,
        /// `RESOURCE_CREATE` accepts a headless Process with a launch and no
        /// placement. `PROCESS_STOP` stops an exact activation for the owner.
        /// Clients must see both this bit and `features_ext.ORGANIZATION`.
        Process = PROCESS = 0x0000_0400,
        /// The server answers the `phux.config.reload/v1` doorbell by storing
        /// a [`ConfigReloadOutcome`](crate::wire::frame::ConfigReloadOutcome)
        /// in place of the nonce: whether it applied its re-read config. A
        /// client reads it back only after seeing the bit; an older server
        /// stores the bare nonce.
        ConfigReloadOutcome = CONFIG_RELOAD_OUTCOME = 0x0000_0800,
        /// `ATTACH_RESOURCE` takes a trailing size: the server applies it to
        /// the Terminal before capturing its first screen, so a subscriber
        /// sized differently gets one screen, not one plus its resize's
        /// replacement. A client MUST see the bit first: an older server
        /// skips the size and sends the screen at the old size.
        AttachSize = ATTACH_SIZE = 0x0000_1000,
        /// `RESOURCE_CREATE` honors `retain_secs`: a Terminal created with
        /// it stays, exited, with its last screen (and in its layout when
        /// placed) for that long. A client MUST see the bit first: an older
        /// server skips the field and keeps no screen.
        CreateRetain = CREATE_RETAIN = 0x0000_2000,
        /// A pane's `ACQUIRE_INPUT` with a `ttl_ms` belongs to the caller's
        /// principal: it outlives the connection, every connection of that
        /// principal may type, and it holds until it expires or one of them
        /// releases it. `RELEASE_INPUT` refuses another holder's lease with
        /// `INPUT_LEASE_HELD`. A client MUST see the bit first: an older
        /// server releases the lease when the connection closes.
        PrincipalLease = PRINCIPAL_LEASE = 0x0000_4000,
        /// The server answers `SEARCH`: text in all that resources still hold
        /// (`crate::search`). A client MUST see the bit first.
        Search = SEARCH = 0x0000_8000,
        /// The server applies `phux.view.size-release/v1`
        /// ([`crate::wire::frame::VIEW_SIZE_RELEASE_KEY`]).
        SizeRelease = SIZE_RELEASE = 0x0001_0000,
        /// The server answers `CHECKOUT` `wait`
        /// ([`crate::checkout::CheckoutRequest::Wait`]).
        CheckoutWait = CHECKOUT_WAIT = 0x0002_0000,
    }
}

impl ServerFeatureExt2 {
    /// The wire mask, not a bit index.
    #[must_use]
    pub const fn mask(self) -> u32 {
        self as u32
    }
}

/// Known bits of the third trailing server capability word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ServerFeatureExt2Set(u32);
impl_server_feature_set!(ServerFeatureExt2Set, ServerFeatureExt2);
