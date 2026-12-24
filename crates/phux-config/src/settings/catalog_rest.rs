//! [`CATALOG`](super::CATALOG) rows after `[notifications]`: voice,
//! organize, update, limits, developer and labs.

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
        key: "organize.jev",
        section: SettingSection::Organize,
        kind: SettingKind::Bool,
        summary: "Let TypeSafe's Jev judge where panes belong (sends pane metadata)",
        detail: "true sends each pane's name, title, directory, and repository to \
                 TypeSafe's Jev, with the key from TYPESAFE_API_KEY or \
                 jev-key-command; never screen contents. false decides by repository \
                 matching even when a key is set.",
        applies: Applies::NextAttach,
    },
    SettingSpec {
        key: "organize.jev-key-command",
        section: SettingSection::Organize,
        kind: SettingKind::Argv,
        summary: "Command that prints the TypeSafe API key for organize's Jev judge",
        detail: "Run when organize.jev is true and TYPESAFE_API_KEY is unset; its trimmed \
                 stdout is the key. Unset means the environment only.",
        applies: Applies::NextAttach,
    },
    SettingSpec {
        key: "organize.offline",
        section: SettingSection::Organize,
        kind: SettingKind::Bool,
        summary: "Organize by repository matching only; send nothing off the machine",
        detail: "true never asks Jev, even with organize.jev: organize places panes by \
                 the repository their directory is in.",
        applies: Applies::NextAttach,
    },
    // -- [update] -----------------------------------------------------------
    SettingSpec {
        key: "update.check",
        section: SettingSection::Update,
        kind: SettingKind::Bool,
        summary: "Look for a newer phux in the background when you attach",
        detail: "At most every six hours, the terminal UI asks GitHub for the latest \
                 release on your channel and toasts a newer one. false sends nothing; \
                 `phux update` still checks when you run it.",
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
        detail: "The desktop app draws its performance overlay (panes built, rows reused, text \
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
        summary: "The app draws typing before the server echoes it",
        detail: "Only the app acts on it; the terminal UI ignores it. Unset, the app on the \
                 desktop predicts for another machine's terminals and the phone waits for \
                 the echo; true and false force it. Replaces experimental.predictive-echo, \
                 which is still read when this is unset.",
        applies: Applies::NextAttach,
    },
    SettingSpec {
        key: "labs.opencode-timeline",
        section: SettingSection::Labs,
        kind: SettingKind::OptionalBool,
        summary: "OpenCode agent sessions open as OpenCode's own timeline in the app",
        detail: "The app lists OpenCode conversations alongside terminals by default on desktop \
                 and phone. On supported hosts you can start a conversation from Sessions. \
                 Set false to hide the conversations and launch controls.",
        applies: Applies::NextAttach,
    },
    SettingSpec {
        key: "labs.opencode-auto-view",
        section: SettingSection::Labs,
        kind: SettingKind::OptionalBool,
        summary: "Switch a shown terminal to OpenCode's timeline when it starts there",
        detail: "The app switches only the terminal on screen when OpenCode starts there; choosing \
                 Terminal stays on the shell, and background terminals never steal focus. Unset and \
                 false leave the terminal in front. Requires labs.opencode-timeline.",
        applies: Applies::NextAttach,
    },
    SettingSpec {
        key: "labs.plugin-ui",
        section: SettingSection::Labs,
        kind: SettingKind::OptionalBool,
        summary: "Plugins' [ui] scripts draw in the desktop app's window",
        detail: "Only a desktop app build with the plugin-ui feature acts on it: an enabled \
                 plugin with a [ui] table runs its scripts in a confined engine and draws \
                 sidebar sections, title bar items and palette commands, once you allow the \
                 capabilities it asks for. Unset and false run none; other clients ignore it.",
        applies: Applies::NextAttach,
    },
    SettingSpec {
        key: "labs.bypane-companion",
        section: SettingSection::Labs,
        kind: SettingKind::OptionalBool,
        summary: "A mobile app shortcut between bypane and the pane that opened it",
        detail: "Only the app's phone layout acts on it, and only with a phux-aware bypane \
                 build. Unset and false show no shortcut; other clients ignore it.",
        applies: Applies::NextAttach,
    },
    SettingSpec {
        key: "labs.flood-screens",
        section: SettingSection::Labs,
        kind: SettingKind::OptionalBool,
        summary: "The app follows a flooding pane as screens instead of every byte",
        detail: "Only the app acts on it, on its next connection, and only against a server \
                 that knows it: while a pane prints faster than the link carries, the app \
                 gets the live screen as row diffs and the pane's history once output stops. \
                 Unset and false receive every byte; other clients ignore it.",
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
    SettingSpec {
        key: "labs.block-model",
        section: SettingSection::Labs,
        kind: SettingKind::OptionalBool,
        summary: "Check every change against the coming 2.0 model",
        detail: "Unset and false do nothing. True keeps a copy of sessions, tabs and panes in \
                 the form phux 2.0 will use, repeats each change in it and logs any \
                 difference. Nothing uses the copy. Apply with phux config reload.",
        applies: Applies::LiveReload,
    },
    SettingSpec {
        key: "labs.blood-ui",
        section: SettingSection::Labs,
        kind: SettingKind::OptionalBool,
        summary: "Attach with the terminal UI written in Blood",
        detail: "Only phux from the blood channel has it, and there unset and true use it; \
                 false goes back to the Rust UI. PHUX_UI=rust or PHUX_UI=blood decides for \
                 one command. Other channels ignore it.",
        applies: Applies::NextAttach,
    },
];
