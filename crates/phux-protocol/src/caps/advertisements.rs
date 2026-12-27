/// One image-transport protocol the client may advertise.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ImageProtocol {
    /// VT340 sixel graphics, transported via DCS.
    Sixel = 1 << 0,
    /// Kitty graphics protocol, transported via APC `G` payloads.
    KittyGraphics = 1 << 1,
    /// iTerm2 inline images, transported via OSC 1337.
    Iterm2 = 1 << 2,
}

u8_flag_set! {
    /// A bit-field of [`ImageProtocol`]s.
    ImageProtocolSet of ImageProtocol { Sixel, KittyGraphics, Iterm2 }
}

/// One keyboard protocol the client may advertise.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum KeyboardProtocol {
    /// Kitty keyboard protocol APC replies.
    Kitty = 1 << 0,
    /// xterm modifyOtherKeys-style replies.
    ModifyOtherKeys = 1 << 1,
}

u8_flag_set! {
    /// A bit-field of [`KeyboardProtocol`]s.
    KeyboardProtocolSet of KeyboardProtocol { Kitty, ModifyOtherKeys }
}

impl KeyboardProtocolSet {
    /// True when no keyboard protocol is advertised.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// The client's advertised capability set. Construct with
/// [`Self::new`] and the `with_*` setters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent HELLO offers, each its own wire field"
)]
pub struct ClientCapabilities {
    /// The client's color tier.
    pub color_support: ColorSupport,
    /// The conformance tiers the client speaks.
    pub layers: LayerSet,
    /// Image protocols the client can render.
    pub image_protocols: ImageProtocolSet,
    /// Keyboard extension protocols the client understands.
    pub kbd_protocols: KeyboardProtocolSet,
    /// Whether OSC 8 hyperlink framing may be forwarded to the client.
    pub hyperlinks: bool,
    /// Preferred compatibility emitter when native is not selected.
    pub output_mode: OutputMode,
    /// The outer terminal's default colors (OSC 10/11), installed on the
    /// server's emulator so OSC queries inside phux answer as they would
    /// outside. `None` for non-TTY and older clients.
    pub default_colors: Option<TerminalDefaultColors>,
    /// Explicit bootstrap profiles, exact native codecs/features, and receive bounds.
    pub bootstrap: BootstrapCapabilities,
    /// Frame compressions this client can inflate (`docs/protocol.md#framing`).
    /// Empty is right for a Unix socket.
    pub compression: CompressionSet,
    /// The ssh endpoints `phux stdio-bridge` stamps on the HELLO it relays
    /// (HELLO field 9, `docs/remote.md#who-can-do-what`).
    pub ssh_origin: Option<crate::wire::ssh_origin::SshOrigin>,
    /// Whether this client can demultiplex per-Terminal QUIC streams. An
    /// explicit offer, never inferred from the transport.
    pub quic_streams: bool,
    /// The resource kinds this client decodes (HELLO field 11); a server
    /// streams no other. Absent on the wire, and by default, it is
    /// [`ResourceKindSet::LEGACY`]; a client that decodes a later kind lists
    /// it explicitly.
    pub resource_kinds: ResourceKindSet,
    /// The device the client says it runs on (HELLO field 12); a label,
    /// absent from older clients.
    pub platform: Option<ClientPlatform>,
    /// The client can review exact credential references and bound provider identity.
    /// Explicit HELLO offer: legacy clients cannot approve opaque credential requests.
    pub credential_approvals: bool,
    /// The client asks its user before opening a link a pane asks for and
    /// answers `open_url` events (HELLO field 14). Only such a client is sent
    /// one.
    pub open_url: bool,
    /// The client handles `clipboard` events as its focused pane's OSC 52
    /// writes and reads (HELLO field 15). Only such a client is sent one.
    pub clipboard: bool,
    /// While this client lags, a native stream may switch to a
    /// `SynthesizedVtStateSync` generation of row diffs paced by `FRAME_ACK`,
    /// and back to native once the pane is quiet (HELLO field 17).
    pub lag_screens: bool,
    /// The dropped connection's [`ServerCapabilities::typed_stream`] (HELLO
    /// field 16): the server answers how much of its typed input arrived
    /// in [`ServerCapabilities::typed_resumed`].
    pub typed_resume: Option<[u8; 16]>,
}

/// Effective default colors reported by the client's outer terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TerminalDefaultColors {
    /// Effective default foreground (OSC 10).
    pub foreground: TerminalColor,
    /// Effective default background (OSC 11).
    pub background: TerminalColor,
}

/// A 24-bit RGB color carried in terminal capability negotiation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct TerminalColor {
    /// Red component.
    pub r: u8,
    /// Green component.
    pub g: u8,
    /// Blue component.
    pub b: u8,
}

impl ClientCapabilities {
    /// The default capability set: truecolor, L1 only, raw output.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            color_support: ColorSupport::TrueColor,
            layers: LayerSet::new(),
            image_protocols: ImageProtocolSet::all(),
            kbd_protocols: KeyboardProtocolSet::all(),
            hyperlinks: true,
            output_mode: OutputMode::Raw,
            default_colors: None,
            bootstrap: BootstrapCapabilities::new(),
            compression: CompressionSet::new(),
            ssh_origin: None,
            quic_streams: false,
            resource_kinds: ResourceKindSet::LEGACY,
            platform: None,
            credential_approvals: false,
            open_url: false,
            clipboard: false,
            lag_screens: false,
            typed_resume: None,
        }
    }

    builder_setters! {
        const fn with_typed_resume(token: Option<[u8; 16]>) => typed_resume;
        const fn with_platform(platform: Option<ClientPlatform>) => platform;
        const fn with_credential_approvals(enabled: bool) => credential_approvals;
        const fn with_open_url(enabled: bool) => open_url;
        const fn with_clipboard(enabled: bool) => clipboard;
        const fn with_lag_screens(enabled: bool) => lag_screens;
        const fn with_resource_kinds(kinds: ResourceKindSet) => resource_kinds;
        const fn with_compression(compression: CompressionSet) => compression;
    }

    /// Builder setter for [`Self::ssh_origin`].
    #[must_use]
    pub const fn with_ssh_origin(mut self, origin: crate::wire::ssh_origin::SshOrigin) -> Self {
        self.ssh_origin = Some(origin);
        self
    }

    builder_setters! {
        const fn with_quic_streams(enabled: bool) => quic_streams;
        const fn with_output_mode(output_mode: OutputMode) => output_mode;
    }

    /// Builder setter for [`Self::default_colors`].
    #[must_use]
    pub const fn with_default_colors(mut self, colors: TerminalDefaultColors) -> Self {
        self.default_colors = Some(colors);
        self
    }
    builder_setters! {
        const fn with_bootstrap(bootstrap: BootstrapCapabilities) => bootstrap;
        const fn with_color_support(color_support: ColorSupport) => color_support;
        const fn with_layers(layers: LayerSet) => layers;
        const fn with_image_protocols(image_protocols: ImageProtocolSet) => image_protocols;
        const fn with_kbd_protocols(kbd_protocols: KeyboardProtocolSet) => kbd_protocols;
        const fn with_hyperlinks(hyperlinks: bool) => hyperlinks;
    }
}

impl Default for ClientCapabilities {
    fn default() -> Self {
        Self::new()
    }
}

/// What the server implements, advertised in `HELLO_OK`. Server-owned
/// capability words append at the end; absent words never imply support.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServerCapabilities {
    /// The conformance tiers the server mounts.
    pub layers: LayerSet,
    /// Additive server-owned protocol features.
    pub features: ServerFeatureSet,
    /// Additive features in the second trailing `u32` of the caps record.
    pub features_ext: ServerFeatureExtSet,
    /// Additive features in the third trailing capability word.
    pub features_ext2: ServerFeatureExt2Set,
    /// The frame compression this server selected for the connection
    /// (`docs/protocol.md#framing`). Always one the client offered.
    pub compression: Compression,
    /// The token naming this connection's typed input (`HELLO_OK` field
    /// 10), for the next connection's [`ClientCapabilities::typed_resume`].
    /// `None` from a server that keeps no count.
    pub typed_stream: Option<[u8; 16]>,
    /// How many `INPUT_KEY` and `INPUT_PASTE` frames the connection the
    /// `HELLO` resumed delivered (`HELLO_OK` field 11). Final: that
    /// connection takes no more. `None` when this server never issued it.
    pub typed_resumed: Option<u64>,
}

impl ServerCapabilities {
    /// The default server capability set: L1 only, no features.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            layers: LayerSet::new(),
            features: ServerFeatureSet::new(),
            features_ext: ServerFeatureExtSet::new(),
            features_ext2: ServerFeatureExt2Set::new(),
            compression: Compression::None,
            typed_stream: None,
            typed_resumed: None,
        }
    }

    builder_setters! {
        const fn with_typed_stream(token: Option<[u8; 16]>) => typed_stream;
        const fn with_typed_resumed(count: Option<u64>) => typed_resumed;
        const fn with_compression(compression: Compression) => compression;
        const fn with_layers(layers: LayerSet) => layers;
        const fn with_features(features: ServerFeatureSet) => features;
        const fn with_features_ext(features: ServerFeatureExtSet) => features_ext;
        const fn with_features_ext2(features_ext2: ServerFeatureExt2Set) => features_ext2;
    }
}

impl Default for ServerCapabilities {
    fn default() -> Self {
        Self::new()
    }
}

/// Detect the client terminal's color tier from environment hints.
///
/// `$COLORTERM`, then `$TERM` (suffixes; `dumb` is mono), then
/// `$TERM_PROGRAM`, falling back to truecolor: an over-claim is recoverable,
/// an under-claim silently degrades.
#[must_use]
pub fn detect_color_support() -> ColorSupport {
    detect_from_env(|key| std::env::var(key).ok())
}

/// [`detect_color_support`] over an injected environment lookup.
fn detect_from_env<F>(env: F) -> ColorSupport
where
    F: Fn(&str) -> Option<String>,
{
    if let Some(ct) = env("COLORTERM") {
        let ct_lc = ct.to_ascii_lowercase();
        if ct_lc == "truecolor" || ct_lc == "24bit" {
            return ColorSupport::TrueColor;
        }
    }

    let term = env("TERM").unwrap_or_default();
    let term_lc = term.to_ascii_lowercase();
    // Ghostty's and phux's own entries carry `Tc` and `setrgbf`.
    let truecolor_entry = matches!(term_lc.as_str(), "xterm-phux" | "xterm-ghostty");
    if truecolor_entry || term_lc.ends_with("-direct") || term_lc.ends_with("-truecolor") {
        return ColorSupport::TrueColor;
    }
    if term_lc.ends_with("-256color") {
        return ColorSupport::Indexed256;
    }
    if !term_lc.is_empty() && !term_lc.contains("color") {
        // `xterm`, `linux`, `vt100`: anything richer carries a suffix.
        if term_lc == "dumb" {
            return ColorSupport::Mono;
        }
        return ColorSupport::Indexed16;
    }

    if let Some(tp) = env("TERM_PROGRAM") {
        let tp_lc = tp.to_ascii_lowercase();
        if tp_lc == "iterm.app" || tp_lc == "wezterm" {
            return ColorSupport::TrueColor;
        }
        if tp_lc == "apple_terminal" {
            return ColorSupport::Indexed256;
        }
    }

    ColorSupport::TrueColor
}
