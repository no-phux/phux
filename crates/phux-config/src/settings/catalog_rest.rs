//! [`CATALOG`](super::CATALOG) rows after `[notifications]`: voice,
//! organize, limits, developer and labs.

use super::{
    Applies, METADATA_VALUE_BYTES_MIN, SettingKind, SettingSection, SettingSpec, U32_MAX,
    VOICE_TIMEOUT_MAX_SECS,
};

/// The rows from `[voice]` on, in section then field order.
pub(super) const ROWS: &[SettingSpec] = &[
    // -- [voice] ------------------------------------------------------------
    SettingSpec {
        key: "voice.transcriber",
        section: SettingSection::Voice,
        kind: SettingKind::Argv,
        summary: "Transcriber command behind TRANSCRIBE; unset refuses the request",
        detail: "An argv the server runs on an uploaded clip. The token {path} is replaced \
                 by the clip's absolute path (appended as a final argument when no argument \
                 contains it); the command's stdout, trimmed, is the transcript. Unset means \
                 TRANSCRIBE is refused with a remedy.",
        applies: Applies::NextSpawn,
    },
    SettingSpec {
        key: "voice.timeout-secs",
        section: SettingSection::Voice,
        kind: SettingKind::OptionalInteger {
            min: 1,
            max: VOICE_TIMEOUT_MAX_SECS,
        },
        summary: "Seconds before the transcriber is killed; unset means 30",
        detail: "The server waits this long for the transcriber before refusing the \
                 request and killing the process. Capped here at 3600 (one hour): the \
                 request is held open the whole time, and an hour is already far past any \
                 useful clip. 0 would refuse every request, so the editor floor is 1.",
        applies: Applies::NextSpawn,
    },
    // -- [organize] ---------------------------------------------------------
    SettingSpec {
        key: "organize.jev-key-command",
        section: SettingSection::Organize,
        kind: SettingKind::Argv,
        summary: "Command that prints the TypeSafe API key for organize's Jev judge",
        detail: "Run when TYPESAFE_API_KEY is unset; its trimmed stdout is the key. Unset \
                 means the environment only, and without a key organize decides by \
                 repository matching.",
        applies: Applies::NextAttach,
    },
    SettingSpec {
        key: "organize.offline",
        section: SettingSection::Organize,
        kind: SettingKind::Bool,
        summary: "Organize by repository matching only; send nothing off the machine",
        detail: "true never asks Jev, even with a key: organize places panes by the \
                 repository their directory is in. Only pane names, titles, directories, \
                 and repositories are ever sent, never screen contents.",
        applies: Applies::NextAttach,
    },
    // -- [limits] -------------------------------------------------------
    SettingSpec {
        key: "limits.metadata-value-bytes",
        section: SettingSection::Limits,
        kind: SettingKind::Integer {
            min: METADATA_VALUE_BYTES_MIN,
            max: U32_MAX,
        },
        summary: "Largest L3 metadata value stored at one key",
        detail: "A SET_METADATA write over this cap is silently refused — the frame has no \
                 reply, so the writer is not told; nothing is stored (ADR-0129). The one \
                 shared metadata store backs every consumer's convention — session names, \
                 tags, and any named layout projection alike — so the cap is global, not per \
                 key family. Floored at 4096 bytes: the built-in agent-session record write \
                 is checked against its own 4096-byte limit only after this cap, so a lower \
                 cap would silently break session-create, rename, and keep-empty metadata too.",
        applies: Applies::NextSpawn,
    },
    // -- [developer] ------------------------------------------------------
    SettingSpec {
        key: "developer.mode",
        section: SettingSection::Developer,
        kind: SettingKind::Bool,
        summary: "Developer mode: observability for working on phux",
        detail: "Rune draws its performance overlay (panes built, rows reused, text \
                 shaped, prepare time) over the terminal area. Labs never depend on it: \
                 every client lists them.",
        applies: Applies::LiveReload,
    },
    // -- [labs] -----------------------------------------------------------
    // One row per `phux_config_core::labs::LABS` entry; a test pins them.
    SettingSpec {
        key: "labs.predictive-echo",
        section: SettingSection::Labs,
        kind: SettingKind::OptionalBool,
        summary: "Mosh-class predictive local echo; unset lets the dial decide",
        detail: "Unset means the transport decides: on over a remote dial, off over the \
                 local Unix socket (a loopback QUIC or WebSocket dial counts as local). true \
                 engages prediction everywhere including UDS; false disables it everywhere \
                 including remote dials. Replaces experimental.predictive-echo, which is \
                 still read when this is unset.",
        applies: Applies::NextAttach,
    },
    SettingSpec {
        key: "labs.opencode-timeline",
        section: SettingSection::Labs,
        kind: SettingKind::OptionalBool,
        summary: "OpenCode agent sessions open as OpenCode's own timeline in Rune",
        detail: "The ordinary Rune desktop and phone graphs link this preview: an existing \
                 OpenCode agent session that names its native session becomes a place the \
                 window can go, drawn as OpenCode's timeline, with its composer when you may \
                 type into the session. Unset and false keep the terminal; other clients \
                 ignore it. It does not add New or Resume entry points.",
        applies: Applies::NextAttach,
    },
    SettingSpec {
        key: "labs.plugin-ui",
        section: SettingSection::Labs,
        kind: SettingKind::OptionalBool,
        summary: "Plugins' [ui] scripts draw in Rune's window",
        detail: "Only a Rune desktop build with the plugin-ui feature acts on it: an enabled \
                 plugin with a [ui] table runs its scripts in a confined engine and draws \
                 sidebar sections, title bar items and palette commands, once you allow the \
                 capabilities it asks for. Unset and false run none; other clients ignore it.",
        applies: Applies::NextAttach,
    },
    SettingSpec {
        key: "labs.bypane-companion",
        section: SettingSection::Labs,
        kind: SettingKind::OptionalBool,
        summary: "A Rune phone shortcut between bypane and the pane that opened it",
        detail: "Only Rune's phone layout acts on it, and only with a phux-aware bypane \
                 build. Unset and false show no shortcut; other clients ignore it.",
        applies: Applies::NextAttach,
    },
    SettingSpec {
        key: "labs.resync-logs",
        section: SettingSection::Labs,
        kind: SettingKind::OptionalBool,
        summary: "Log routine terminal backpressure recovery",
        detail: "Unset and false keep routine resyncs quiet; true logs each full terminal \
                 output queue that triggers a resync. Failed recoveries still warn. \
                 Apply with phux config reload.",
        applies: Applies::LiveReload,
    },
];
