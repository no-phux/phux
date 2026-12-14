//! The `Panes` verbs that write into a pane: `send-keys`, `upload`, `paste`, and `run`.

use crate::commands::{JsonOpt, RemoteOpt};
use usage::Args;

/// Send keys to a pane.
#[derive(Debug, Args)]
#[usage(
    about = "Send keys to a pane",
    long_about = "Send keys to a pane\n\n\
            Each KEY is a named key or a literal string. A key is any \
            `[keybindings]` name (`Enter`, `Tab`, `BackTab`, `Escape`, `Space`, \
            `Backspace`, `Up`, `Down`, `Left`, `Right`, `Home`, `End`, `PageUp`, \
            `PageDown`, `Insert`, `Delete`, `F1`-`F24`) or tmux name (`PPage`, \
            `NPage`, `IC`, `DC`, `BTab`, `BSpace`), in any case, optionally after \
            `C-`, `M-` or `S-` (`C-c`, `M-x`, `C-Space`). A word written like a \
            key name that is none (`PageUpp`, `F25`, `C-cc`) is refused with exit \
            2 and nothing is sent; any other word is text. A literal run \
            immediately before `Enter` is delivered as a paste followed by the \
            real key, and all the keys reach the pane as one unit that no other \
            client's input can split. The pane is neither attached nor \
            resized.\n\n\
            Flags (`--json`, `--socket`) MUST precede TARGET: anything after \
            TARGET is taken as a key to send, and a word spelled like a flag \
            there (`--json`) is refused with exit 2. Type such text with \
            `phux paste`.\n\n\
            A failure partway carries `error.recovery` in `--json`: part of the \
            keys reached the pane, so read it before sending again.\n\n\
            With `--when-quiet`, the server holds the keys until no attached \
            client has typed into the pane for that long and no typed line is \
            left unsubmitted, then writes them whole. If that does not happen \
            within `--timeout`, nothing is sent and it exits 124.\n\n\
",
    example = "phux send-keys demo \"echo hi\" Enter",
    example = "phux send-keys work:1.0 C-c",
    example = "phux send-keys --when-quiet 2 --timeout 5m @7 \"run the tests\" Enter"
)]
pub(crate) struct SendKeysArgs {
    /// Target selector: session, session:tab, session:tab.pane,
    /// @id, or `.` (focused). `=` is unsupported by headless commands.
    #[usage(complete = crate::commands::completers::targets)]
    pub(crate) target: String,

    /// Keys to send: named keys and/or literal strings, in order.
    #[usage(trailing_var_arg, required)]
    pub(crate) keys: Vec<String>,

    /// Hold the keys until nobody has typed into the pane for this long
    /// and no typed line is pending, then send them whole. A bare number is
    /// seconds. Use it when a person may be typing in the pane.
    #[usage(long, value_name = "DURATION")]
    pub(crate) when_quiet: Option<crate::commands::duration::DurationArg>,

    /// With `--when-quiet`, give up after this long, send nothing, and exit
    /// 124. A bare number is seconds. Defaults to 60s.
    #[usage(long, value_name = "DURATION", requires("--when-quiet"))]
    pub(crate) timeout: Option<crate::commands::duration::DurationArg>,

    #[usage(flatten)]
    pub(crate) json: JsonOpt,
}

/// Upload a local file without attaching or submitting input
#[derive(Debug, Args)]
#[usage(
    long_about = "Upload a local file without attaching or submitting input

The file is read from this client's filesystem, not the pane's working directory. Prints the path it landed at on the machine that runs the pane, which may be another machine. Does not attach, resize, paste, or submit input, and never pairs over ssh. --json prints the receipt for completed, refused, or unknown outcomes. Refused and unknown exit nonzero: do not blindly retry.",
    example = "phux upload @7 ./screenshot.png",
    example = "phux upload --json work:1.0 notes.md",
    after_help = "See also: `phux download` fetches a file from the server, `phux cp` copies one between machines, and `phux share` syncs a folder."
)]
pub(crate) struct UploadArgs {
    /// Target selector: session, session:tab.pane, @id, or `.`.
    #[usage(complete = crate::commands::completers::targets)]
    pub(crate) target: String,
    /// File on this client's filesystem.
    pub(crate) file: std::path::PathBuf,
    /// Override the inferred extension (1–16 ASCII alphanumeric characters).
    #[usage(long)]
    pub(crate) extension: Option<String>,
    /// Overall deadline, from 1s to 1h. A bare number is seconds.
    #[usage(long, default = "60s", value_name = "DURATION")]
    pub(crate) timeout: crate::commands::duration::DurationArg<
        crate::commands::duration::Secs,
        1_000,
        { crate::commands::duration::HOUR_MS },
    >,
    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,
    #[usage(flatten)]
    pub(crate) remote: RemoteOpt,
}

/// Paste text into a pane.
#[derive(Debug, Args)]
#[usage(
    about = "Paste text into a pane",
    long_about = "Paste text into a pane\n\n\
            Delivers the payload as one paste event, so the pane is neither \
            attached nor resized. With bracketed paste on, the program \
            receives it as a single block; otherwise the bytes arrive as if \
            typed.\n\n\
            A paste inserts; it does not submit. With `--submit`, Enter \
            follows the text in the same single input: the pane receives \
            the text and then the submit, and no other client's keystrokes \
            can land between them. One trailing newline is dropped, since \
            Enter takes its place. A server or pane that cannot take both \
            as one input refuses it and nothing is sent. `phux send` is \
            this verb.\n\n\
            Omit TEXT to read the payload from stdin.\n\n\
            With `--when-quiet`, the server holds the paste until no attached \
            client has typed into the pane for that long and no typed line is \
            left unsubmitted. If that does not happen within `--timeout`, \
            nothing is pasted and it exits 124.",
    example = "phux paste demo 'SELECT count(*) FROM users;'",
    example = "git diff | phux paste review",
    example = "phux paste --when-quiet 2 @7 'run the tests'",
    example = "phux send --submit @7 'run the tests'",
    example = "cat prompt.md | phux send --submit --when-quiet 2 @7"
)]
pub(crate) struct PasteArgs {
    /// Target selector: session, session:tab, session:tab.pane,
    /// @id, or `.` (focused). `=` is unsupported by headless commands.
    #[usage(complete = crate::commands::completers::targets)]
    pub(crate) target: String,

    /// Text to paste. Omit to read the payload from stdin.
    pub(crate) text: Option<String>,

    /// Mark the payload untrusted: the pane's untrusted-paste policy
    /// (reject by default) may drop an unsafe payload, such as anything
    /// multiline. Without this flag the paste is forwarded verbatim.
    #[usage(long)]
    pub(crate) untrusted: bool,

    /// Press Enter after the text, in the same single input, so nothing
    /// can type between them. Drops one trailing newline from the text.
    #[usage(long)]
    pub(crate) submit: bool,

    /// Hold the paste until nobody has typed into the pane for this long
    /// and no typed line is pending. A bare number is seconds.
    #[usage(long, value_name = "DURATION")]
    pub(crate) when_quiet: Option<crate::commands::duration::DurationArg>,

    /// With `--when-quiet`, give up after this long, paste nothing, and exit
    /// 124. A bare number is seconds. Defaults to 60s.
    #[usage(long, value_name = "DURATION", requires("--when-quiet"))]
    pub(crate) timeout: Option<crate::commands::duration::DurationArg>,

    #[usage(flatten)]
    pub(crate) json: JsonOpt,
}

/// Run a command in a pane and capture its exit code.
#[derive(Debug, Args)]
#[usage(
    about = "Run a command in a pane and capture its exit code",
    long_about = "Run a command in a pane and capture its exit code\n\n\
            Reports the command's exit code, output, and duration. It drives \
            sh, bash, zsh, and fish, and refuses (exit 2) when a shell is not \
            what is reading the pane unless `--force` is given. The process \
            exit code mirrors the command's, and is 125 when `phux` gives up \
            on `--timeout`. Giving up does not stop the command or retract \
            input already delivered. The pane is neither attached nor \
            resized.\n\n\
            Flags (`--timeout`, `--force`, `--json`, `--socket`) MUST precede \
            TARGET, or they are swallowed into the trailing command.",
    example = "phux run build \"cargo test\"",
    example = "phux run --timeout 30 work:1.0 \"cargo test\""
)]
pub(crate) struct RunArgs {
    /// Target selector: session, session:tab, session:tab.pane,
    /// @id, or `.` (focused). `=` is unsupported by headless commands.
    #[usage(complete = crate::commands::completers::targets)]
    pub(crate) target: String,

    /// The command line: all trailing args, joined with spaces.
    #[usage(trailing_var_arg, required)]
    pub(crate) command: Vec<String>,

    /// Give up after this long (exit 125), counted from the start of the
    /// command. A bare number is seconds. Default: 10m. Pass 0 to wait
    /// indefinitely.
    #[usage(long, value_name = "DURATION")]
    pub(crate) timeout: Option<crate::commands::duration::DurationArg>,

    /// Skip the available-shell precondition. Types the command line
    /// into the pane whatever is running there.
    #[usage(long)]
    pub(crate) force: bool,

    #[usage(flatten)]
    pub(crate) json: JsonOpt,
}
