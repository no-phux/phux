//! The value types and flattened option groups the verbs share.

use phux_protocol::wire::frame::TerminalSignal;
use usage::{Args, ValueEnum};

/// CLI signal names for `phux signal TARGET SIGNAL`, mapped to the
/// wire [`TerminalSignal`]. The POSIX spellings a `kill(1)` user types
/// (`TERM`, `SIGTERM`, `INT`, ...) are accepted as hidden aliases, in any
/// case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
#[usage(ignore_case)]
pub(crate) enum SignalArg {
    /// SIGINT — the Ctrl-C equivalent.
    #[usage(alias = "int", alias = "sigint")]
    Interrupt,
    /// SIGSTOP — pause the process group (reversible via `resume`).
    #[usage(alias = "stop", alias = "sigstop")]
    Freeze,
    /// SIGCONT — resume a frozen process group.
    #[usage(alias = "cont", alias = "sigcont")]
    Resume,
    /// SIGTERM — request graceful termination.
    #[usage(alias = "term", alias = "sigterm")]
    Terminate,
    /// SIGKILL — force termination.
    #[usage(alias = "sigkill")]
    Kill,
}

impl SignalArg {
    /// The name a user types, and the `--json` `signal` field.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Interrupt => "interrupt",
            Self::Freeze => "freeze",
            Self::Resume => "resume",
            Self::Terminate => "terminate",
            Self::Kill => "kill",
        }
    }
}

/// Parsed `--split`. `horizontal` stacks the new pane below; `vertical`
/// places it to the right. Creation verbs and existing-pane edits share
/// this meaning. `h` / `v` are accepted shorthands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum SpawnSplit {
    #[usage(visible_alias = "h")]
    Horizontal,
    #[usage(visible_alias = "v")]
    Vertical,
}

/// The shell `phux completion` writes a script for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum CompletionShell {
    Bash,
    Elvish,
    Zsh,
    Fish,
    Nu,
    // Spelled as the shell is (`powershell`, `pwsh`); `power-shell`, the
    // derived kebab-case word this once was, stays accepted.
    #[usage(name = "powershell", alias = "power-shell", alias = "pwsh")]
    PowerShell,
}

impl From<CompletionShell> for usage::complete::Shell {
    fn from(shell: CompletionShell) -> Self {
        match shell {
            CompletionShell::Bash => Self::Bash,
            CompletionShell::Elvish => Self::Elvish,
            CompletionShell::Zsh => Self::Zsh,
            CompletionShell::Fish => Self::Fish,
            CompletionShell::Nu => Self::Nu,
            CompletionShell::PowerShell => Self::PowerShell,
        }
    }
}

/// One `KEY=VALUE` assignment for `phux new --env`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EnvAssignment {
    pub key: String,
    pub value: String,
}

impl std::str::FromStr for EnvAssignment {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        parse_env_assignment(value).map(|(key, value)| Self { key, value })
    }
}

/// `phux snapshot --format`: which server-side Formatter rendering to
/// request (`docs/scripting.md#reading-a-screen`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum SnapshotFormat {
    /// The screen's text, as without `--format`.
    Text,
    /// HTML with inline styles.
    Html,
    /// VT escape sequences (colors, styles, hyperlinks).
    Vt,
}

impl SnapshotFormat {
    /// `GET_SCREEN`'s wire byte for this format (D9).
    #[must_use]
    pub(crate) const fn wire_byte(self) -> u8 {
        match self {
            Self::Text => phux_client::snapshot::SCREEN_FORMAT_NONE,
            Self::Html => phux_client::snapshot::SCREEN_FORMAT_HTML,
            Self::Vt => phux_client::snapshot::SCREEN_FORMAT_VT,
        }
    }
}

/// Output format for a recording, shared by `--rec-format` on the attach
/// path and `--format` on the `rec` verb.
///
/// `Apng` covers both the `.png` and `.apng` extensions: a recording is an
/// animation, and this surface never produces a still frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum RecFormat {
    /// asciinema cast — the archival, re-renderable artifact.
    Cast,
    /// Animated GIF — shareable and embeddable anywhere.
    Gif,
    /// Animated PNG — truecolor, no quantization, larger files.
    Apng,
}

/// The `--rec` / `--rec-format` pair, flattened into exactly the two paths
/// that raise a TUI (naked `phux` and `phux attach`) so headless verbs do
/// not advertise it. Headless capture is `phux rec`.
#[derive(Debug, Args)]
pub(crate) struct RecOpts {
    /// Record this session (.cast, .gif, or .apng)
    #[usage(long = "rec", value_name = "PATH")]
    pub(crate) rec: Option<std::path::PathBuf>,

    /// Recording format, overriding PATH's extension
    #[usage(long = "rec-format", value_enum, value_name = "FMT", requires("--rec"))]
    pub(crate) rec_format: Option<RecFormat>,
}

/// The shared `--json` declaration for the core server-talking verbs.
/// Verb-scoped rather than global so help stays honest, and with no `-j`
/// short flag (`docs/scripting.md#json-output-and-errors`).
#[derive(Debug, Args)]
pub(crate) struct JsonOpt {
    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,
}

/// The `--remote` target the headless session verbs share.
#[derive(Debug, Args)]
pub(crate) struct RemoteOpt {
    /// Use the server on another machine (`phux help remote`).
    #[usage(long, value_name = "HOST", complete = crate::commands::completers::hosts)]
    pub(crate) remote: Option<String>,
}

/// Parse one environment assignment without imposing shell-variable naming
/// rules: `execve` only forbids an empty key, `=`, and NUL.
fn parse_env_assignment(value: &str) -> Result<(String, String), String> {
    let (key, value) = value
        .split_once('=')
        .ok_or_else(|| "environment assignment must be KEY=VALUE".to_owned())?;
    if key.is_empty() {
        return Err("environment key must not be empty".to_owned());
    }
    if key.contains('\0') || value.contains('\0') {
        return Err("environment assignment must not contain NUL".to_owned());
    }
    Ok((key.to_owned(), value.to_owned()))
}

impl From<SignalArg> for TerminalSignal {
    fn from(arg: SignalArg) -> Self {
        match arg {
            SignalArg::Interrupt => Self::Interrupt,
            SignalArg::Freeze => Self::Freeze,
            SignalArg::Resume => Self::Resume,
            SignalArg::Terminate => Self::Terminate,
            SignalArg::Kill => Self::Kill,
        }
    }
}

/// How much a `phux notify` note matters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
#[usage(ignore_case)]
pub(crate) enum NoteLevelArg {
    /// Something worth knowing.
    #[default]
    Info,
    /// Something to look at.
    #[usage(alias = "warning")]
    Warn,
    /// Something went wrong.
    Error,
}

/// A pane's `phux notify-mode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
#[usage(ignore_case)]
pub(crate) enum NotifyModeArg {
    /// Notifications as configured.
    On,
    /// Marks and counts only: no toast, sound, or system notification.
    UnreadOnly,
    /// Like `unread-only`, and left out of counts such as the Dock's.
    Off,
}

impl NotifyModeArg {
    pub(crate) const fn notices(self) -> phux_core::block::Notices {
        use phux_core::block::Notices;
        match self {
            Self::On => Notices::On,
            Self::UnreadOnly => Notices::UnreadOnly,
            Self::Off => Notices::Off,
        }
    }
}

/// What follows a command that no server has. It is refused in words, whatever
/// it was given.
#[derive(Debug, usage::Args)]
pub(crate) struct Refused {
    #[usage(value_name = "ARGS", trailing_var_arg, allow_hyphen_values, hide)]
    words: Vec<String>,
}
