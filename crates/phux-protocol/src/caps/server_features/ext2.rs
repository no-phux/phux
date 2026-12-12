//! Additive features after the full second capability word.
/// One feature in the third trailing `HELLO_OK.server_caps` word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u32)]
#[non_exhaustive]
pub enum ServerFeatureExt2 {
    /// All archived relaunch entry points enforce current host templates or an
    /// exact ephemeral local-owner recipe decision. Absence forbids replay.
    ArchivedLaunchAdmission = 0x0000_0001,
    /// Atomic, journaled current-host named session resolution
    /// (`SESSION_ENSURE`). A client MUST see the bit before sending it.
    SessionEnsure = 0x0000_0002,
    /// The server is the registry of forwards' listeners: it answers
    /// `FORWARD_LISTEN`, `FORWARD_ANNOUNCE`, `FORWARD_LIST`, and
    /// `FORWARD_STOP`, and sends `forward_accepted` and `forward_stopped`
    /// (`docs/ssh.md#forwarding-a-port`). Advertised only beside
    /// `features_ext.FORWARD_TCP`; a client MUST see the bit first.
    ForwardRegistry = 0x0000_0004,
    /// The server answers `FORWARD_OPEN_UNIX`: it connects to a Unix socket
    /// its `[forward] allow` lists. Advertised only beside
    /// `features_ext.FORWARD_TCP`; a client MUST see the bit first.
    ForwardUnix = 0x0000_0008,
    /// The server answers `SHARE`: read, write, list, and remove files in a
    /// named share (`docs/share.md`). Advertised only while `[share] enabled`
    /// is true. A client MUST see the bit first.
    Share = 0x0000_0010,
    /// The server answers `AGENT_SESSION_ENDPOINT`: the provider endpoint of
    /// one of its agent sessions (`docs/protocol-files.md#agent-provider-endpoints`).
    /// A client MUST see the bit first.
    AgentSessionEndpoint = 0x0000_0020,
    /// The server answers `CLIPBOARD_COPY`, `CLIPBOARD_PASTE` and
    /// `CLIPBOARD_REFUSE`: a pane reaches the clipboard of the person typing
    /// into it (`crate::clipboard`). A client MUST see the bit first.
    Clipboard = 0x0000_0040,
    /// The server answers `HOLD_CLOSE` and `REOPEN_CLOSED`: a closed pane,
    /// tab or session keeps running for a grace and can be put back. A
    /// client MUST see the bit first.
    UndoClose = 0x0000_0080,
    /// The server honors `APPLY_INPUT.quiet_ms`: it writes the batch only
    /// once no attached client is typing into the pane. A client MUST see
    /// the bit first: an older server ignores the field and writes at once.
    QuietInput = 0x0000_0100,
    /// The server answers `GET_SCREEN` with `GET_SCREEN_SINCE_AGENT`: only
    /// what a pane printed after its current agent registered. A client
    /// MUST see the bit first.
    ScreenSinceAgent = 0x0000_0200,
}
impl ServerFeatureExt2 {
    /// Known features, in bit order.
    pub const ALL: &'static [Self] =
        &[
            Self::ArchivedLaunchAdmission,
            Self::SessionEnsure,
            Self::ForwardRegistry,
            Self::ForwardUnix,
            Self::Share,
            Self::AgentSessionEndpoint,
            Self::Clipboard,
            Self::UndoClose,
            Self::QuietInput,
            Self::ScreenSinceAgent,
        ];
    /// Capability catalog name.
    #[must_use]
    pub const fn wire_name(self) -> &'static str {
        match self {
            Self::ArchivedLaunchAdmission => "ARCHIVED_LAUNCH_ADMISSION",
            Self::SessionEnsure => "SESSION_ENSURE",
            Self::ForwardRegistry => "FORWARD_REGISTRY",
            Self::ForwardUnix => "FORWARD_UNIX",
            Self::Share => "SHARE",
            Self::AgentSessionEndpoint => "AGENT_SESSION_ENDPOINT",
            Self::Clipboard => "CLIPBOARD",
            Self::UndoClose => "UNDO_CLOSE",
            Self::QuietInput => "QUIET_INPUT",
            Self::ScreenSinceAgent => "SCREEN_SINCE_AGENT",
        }
    }
    /// The wire mask, not a bit index.
    #[must_use]
    pub const fn mask(self) -> u32 { self as u32 }
}

/// Known bits of the third trailing server capability word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ServerFeatureExt2Set(u32);
impl ServerFeatureExt2Set {
    /// No advertised third-word features.
    #[must_use]
    pub const fn new() -> Self { Self(0) }
    /// All known third-word features.
    #[must_use]
    pub const fn all() -> Self { Self(Self::with(ServerFeatureExt2::ALL).0) }
    /// Construct from known features.
    #[must_use]
    pub const fn with(features: &[ServerFeatureExt2]) -> Self {
        let mut bits = 0; let mut i = 0;
        while i < features.len() { bits |= features[i] as u32; i += 1; }
        Self(bits)
    }
    /// Copy with one feature cleared.
    #[must_use]
    pub const fn without(self, feature: ServerFeatureExt2) -> Self { Self(self.0 & !(feature as u32)) }
    /// Whether the feature is present.
    #[must_use]
    pub const fn contains(self, feature: ServerFeatureExt2) -> bool { self.0 & feature as u32 != 0 }
    /// Whether no known feature is present.
    #[must_use]
    pub const fn is_empty(self) -> bool { self.0 == 0 }
    /// Known wire bits only.
    #[must_use]
    pub const fn as_wire(self) -> u32 { self.0 & Self::all().0 }
    /// Decode known bits and skip future additions.
    #[must_use]
    pub const fn from_wire(bits: u32) -> Self { Self(bits & Self::all().0) }
    /// Iterate known features in wire order.
    pub fn iter(self) -> impl Iterator<Item = ServerFeatureExt2> {
        ServerFeatureExt2::ALL.iter().copied().filter(move |feature| self.contains(*feature))
    }
}
