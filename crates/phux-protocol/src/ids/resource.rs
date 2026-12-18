//! Resource identity: the server instance, satellite hosts, [`ResourceId`],
//! [`ResourceKind`], and [`FrameId`].

/// The server's resource id space, 16 random bytes (`docs/protocol.md#commands-events-resources`,
/// ADR-0109).
///
/// Re-minted whenever the `ResourceId` allocator restarts, so
/// `KILL_RESOURCE_IF` cannot land on a pane that merely reuses an id. Opaque;
/// distinct from `HELLO_OK.server_id`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ServerInstance([u8; 16]);

impl ServerInstance {
    /// Wrap 16 token bytes.
    #[must_use]
    pub const fn new(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    /// Borrow the 16-byte wire representation.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

/// Opaque federation host token for a [`ResourceId::Satellite`] (ADR-0007).
/// A `Box<str>` keeps [`ResourceId`] at 24 bytes.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
pub struct SatelliteHost(Box<str>);

impl SatelliteHost {
    /// Wrap a host token verbatim; the federation handshake validates it.
    #[must_use]
    pub fn new(host: impl Into<String>) -> Self {
        Self(host.into().into_boxed_str())
    }

    /// Borrow the underlying host token.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Consume and return the underlying host token.
    #[must_use]
    pub fn into_string(self) -> String {
        self.0.into_string()
    }
}

impl core::fmt::Display for SatelliteHost {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<String> for SatelliteHost {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

impl From<&str> for SatelliteHost {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

/// Wire tag byte for [`ResourceId::Local`].
pub const RESOURCE_ID_TAG_LOCAL: u8 = 0;
/// Wire tag byte for [`ResourceId::Satellite`].
pub const RESOURCE_ID_TAG_SATELLITE: u8 = 1;

/// Wire identifier for a served resource (ADR-0016): owned by this server,
/// or by a federation peer. A non-hub decoder MUST accept `Satellite` and
/// answer [`UnsupportedSatelliteRoute`].
///
/// [`UnsupportedSatelliteRoute`]: crate::wire::frame::ErrorCode::UnsupportedSatelliteRoute
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
pub enum ResourceId {
    /// A resource owned by the receiving server (wire tag = 0).
    Local {
        /// Monotonic per-server identifier.
        id: u32,
    },
    /// A resource owned by a federation peer (wire tag = 1). A hub rewrites
    /// it to the peer's `Local` space and re-tags replies.
    Satellite {
        /// Federation peer that owns the resource.
        host: SatelliteHost,
        /// Peer-local identifier (scope: `host`).
        id: u32,
    },
}

impl ResourceId {
    /// Construct a `Local` resource id.
    #[must_use]
    pub const fn local(id: u32) -> Self {
        Self::Local { id }
    }

    /// Construct a `Satellite` resource id. Non-hub servers MUST NOT emit one.
    #[must_use]
    pub fn satellite(host: impl Into<SatelliteHost>, id: u32) -> Self {
        Self::Satellite {
            host: host.into(),
            id,
        }
    }

    /// Same as [`Self::local`].
    #[must_use]
    pub const fn new(raw: u32) -> Self {
        Self::local(raw)
    }

    /// `Some(id)` for a [`Local`](Self::Local) id, `None` for a satellite.
    #[must_use]
    pub const fn local_id(&self) -> Option<u32> {
        match self {
            Self::Local { id } => Some(*id),
            Self::Satellite { .. } => None,
        }
    }

    /// The federation host that owns this resource, or `None` for
    /// [`Local`](Self::Local).
    #[must_use]
    pub const fn host(&self) -> Option<&SatelliteHost> {
        match self {
            Self::Local { .. } => None,
            Self::Satellite { host, .. } => Some(host),
        }
    }

    /// `true` iff this is a [`Local`](Self::Local) resource id.
    #[must_use]
    pub const fn is_local(&self) -> bool {
        matches!(self, Self::Local { .. })
    }

    /// The link that shows this pane in a client: `phux://pane/@3`, or
    /// `phux://pane/HOST/@3` for a satellite's pane.
    #[must_use]
    pub fn pane_link(&self) -> String {
        format!("phux://pane/{self}")
    }
}

impl Default for ResourceId {
    fn default() -> Self {
        Self::local(0)
    }
}

/// The canonical direct selector a user types back (`@N`, `host/@N`), so an
/// error message that names a resource names it the way the CLI addresses
/// it. `Debug` keeps the structural form.
impl core::fmt::Display for ResourceId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Local { id } => write!(f, "@{id}"),
            Self::Satellite { host, id } => write!(f, "{host}/@{id}"),
        }
    }
}

/// Wire tag byte for [`ResourceKind::Terminal`].
pub const RESOURCE_KIND_TAG_TERMINAL: u8 = 0;
/// Wire tag byte for [`ResourceKind::AgentSession`].
pub const RESOURCE_KIND_TAG_AGENT_SESSION: u8 = 1;
/// Wire tag of [`ResourceKind::AccessibilityTree`].
pub const RESOURCE_KIND_TAG_ACCESSIBILITY_TREE: u8 = 2;
/// Wire tag of [`ResourceKind::PixelSurface`].
pub const RESOURCE_KIND_TAG_PIXEL_SURFACE: u8 = 3;
/// Wire tag of [`ResourceKind::Document`].
pub const RESOURCE_KIND_TAG_DOCUMENT: u8 = 4;
/// Wire tag of [`ResourceKind::Process`].
pub const RESOURCE_KIND_TAG_PROCESS: u8 = 5;

/// What backs a served resource.
///
/// An open `u8` enum: an unrecognised tag decodes as [`ResourceKind::Unknown`]
/// so an older peer refuses the operation instead of dropping the connection.
/// Tags are never reused.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[non_exhaustive]
pub enum ResourceKind {
    /// A PTY plus libghostty terminal (wire tag = 0); the only kind that
    /// takes structured `INPUT_*` frames, grid resize, screen reads,
    /// history, and signals. Document kinds take typed intents through
    /// `SEND_DOCUMENT_INPUT` instead.
    #[default]
    Terminal,
    /// A producer-fed agent event stream (wire tag = 1), bound to a parent
    /// that hosts agents: one whose handle carries the `AgentParent`
    /// companion, which today only a Terminal does.
    AgentSession,
    /// A producer-fed accessibility tree of an application, bound to the
    /// parent its producer runs in, today a Terminal (wire tag = 2). Newest
    /// snapshot wins.
    AccessibilityTree,
    /// A producer-fed pixel surface, a window or display as PNG or JPEG images,
    /// bound to the parent its producer runs in, today a Terminal (wire tag
    /// = 3). Newest image wins; its size is the surface's geometry.
    PixelSurface,
    /// A producer-fed document of any content type (a MIME type fixed when
    /// it is opened), bound to the parent its producer runs in, today a
    /// Terminal (wire tag = 4). Newest document wins.
    Document,
    /// A kind this build does not recognise, preserved for relays.
    Unknown {
        /// The unrecognised wire tag.
        tag: u8,
    },
    /// A headless root launched by `RESOURCE_CREATE` (wire tag = 5).
    /// Observe its activation and outcome through `GET_ORGANIZATION`.
    /// It has no PTY, placement, input, or attach stream.
    Process,
}

impl ResourceKind {
    /// Stable wire tag byte.
    #[must_use]
    pub const fn as_wire(self) -> u8 {
        match self {
            Self::Terminal => RESOURCE_KIND_TAG_TERMINAL,
            Self::AgentSession => RESOURCE_KIND_TAG_AGENT_SESSION,
            Self::AccessibilityTree => RESOURCE_KIND_TAG_ACCESSIBILITY_TREE,
            Self::PixelSurface => RESOURCE_KIND_TAG_PIXEL_SURFACE,
            Self::Document => RESOURCE_KIND_TAG_DOCUMENT,
            Self::Process => RESOURCE_KIND_TAG_PROCESS,
            Self::Unknown { tag } => tag,
        }
    }

    /// Decode a wire tag; never fails.
    #[must_use]
    pub const fn from_wire(tag: u8) -> Self {
        match tag {
            RESOURCE_KIND_TAG_TERMINAL => Self::Terminal,
            RESOURCE_KIND_TAG_AGENT_SESSION => Self::AgentSession,
            RESOURCE_KIND_TAG_ACCESSIBILITY_TREE => Self::AccessibilityTree,
            RESOURCE_KIND_TAG_PIXEL_SURFACE => Self::PixelSurface,
            RESOURCE_KIND_TAG_DOCUMENT => Self::Document,
            RESOURCE_KIND_TAG_PROCESS => Self::Process,
            other => Self::Unknown { tag: other },
        }
    }

    /// `true` iff this is the PTY-backed Terminal kind.
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Terminal)
    }

    /// `true` for the kinds whose catalog stream delivers whole documents
    /// (`AccessibilityTree`, `PixelSurface`, `Document`): every stream frame
    /// is a newer whole document, and the newest one is the one to show.
    #[must_use]
    #[inline]
    pub const fn is_document(self) -> bool {
        match crate::kinds::kind_spec(self) {
            Some(spec) => spec.stream.delivers(crate::kinds::Delivery::WholeDocument),
            None => false,
        }
    }

    /// `true` when a resource of this kind can occupy an arrangement leaf,
    /// as its catalog row says. `AgentSession` and `Process` cannot.
    /// An unknown kind counts, because
    /// a newer peer may have placed one and pruning it would lose that
    /// placement.
    #[must_use]
    #[inline]
    pub const fn can_occupy_leaf(self) -> bool {
        match crate::kinds::kind_spec(self) {
            Some(spec) => spec.leaf,
            None => true,
        }
    }

    /// Lower-case stable name from the catalog (`terminal`,
    /// `agent_session`, `accessibility_tree`, `pixel_surface`, `document`,
    /// `process`), or `unknown`.
    #[must_use]
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match crate::kinds::kind_spec(self) {
            Some(spec) => spec.key,
            None => "unknown",
        }
    }
}

impl core::fmt::Display for ResourceKind {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Unknown { tag } => write!(f, "unknown({tag})"),
            other => f.write_str(other.as_str()),
        }
    }
}

/// Monotonic per-terminal frame id; `0` is the empty initial frame.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Default,
    serde::Serialize,
    serde::Deserialize,
)]
pub struct FrameId(pub u64);

impl FrameId {
    /// The empty initial frame, before any output.
    pub const ZERO: Self = Self(0);

    /// Advance to the next frame.
    #[must_use]
    pub const fn next(self) -> Self {
        Self(self.0.wrapping_add(1))
    }
}

impl core::fmt::Display for FrameId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "FrameId({})", self.0)
    }
}
