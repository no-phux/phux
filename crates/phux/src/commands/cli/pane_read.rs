//! The `Panes` verbs that read a pane: `snapshot`, `search`, `wait`, `watch`,
//! and `on`.

use crate::commands::{JsonOpt, SnapshotFormat};
use usage::Args;

/// Read a pane's screen, or a document, as text or JSON
///
/// Reads what is on screen as JSON (`--json`) or a boxed text view; piped,
/// the text is the rows alone. The read neither attaches nor resizes the
/// pane, so it is safe to poll a pane another client is using. Omit TARGET for the most-recently-focused
/// session.
///
/// A TARGET naming a document resource (`@N` or `^key`) is read by its
/// kind: an accessibility tree prints its JSON, a text document its
/// content, and a pixel surface needs `--out FILE`. The screen flags
/// apply to a pane only.
#[derive(Debug, Args)]
#[usage(
    example = "phux snapshot work",
    example = "phux snapshot --scrollback @7",
    example = "phux snapshot --scrollback=40 work",
    example = "phux snapshot @7 --tail 40",
    example = "phux snapshot --to-cursor --tail 5 @7",
    example = "phux snapshot --since-agent --tail 200 @7",
    example = "phux snapshot --json @7"
)]
pub(crate) struct SnapshotArgs {
    /// Target selector. Omit for the most-recently-focused session.
    #[usage(value_name = "TARGET", complete = crate::commands::completers::targets)]
    pub(crate) session: Option<String>,

    #[usage(flatten)]
    pub(crate) json: JsonOpt,

    /// Include all retained history above the viewport. Use `--scrollback=N`
    /// for the most recent N rows; a following word is TARGET, never N.
    #[usage(
        long,
        value_name = "N",
        num_args = 0..=1,
        default_missing = "0",
        require_equals
    )]
    pub(crate) scrollback: Option<u32>,

    /// Populate the JSON `cells` array with per-cell styles and the
    /// prompt and command marks a shell reports (sparse). No effect on the
    /// boxed view.
    #[usage(long)]
    pub(crate) cells: bool,

    /// Return the last N rendered rows. Bare `--tail` returns 80; `--tail 0`
    /// returns all, capped at 10000. `--json` keeps the whole viewport, so
    /// its row indices still address the grid; `truncated` reports any
    /// dropped rows.
    // 80 and 10000 are `phux_core::screen::ROW_WINDOW_DEFAULT` and
    // `ROW_WINDOW_MAX`; `commands::snapshot`'s tests pin them together.
    #[usage(long, value_name = "N", num_args = 0..=1, default_missing = "80")]
    pub(crate) tail: Option<u32>,

    /// Join soft-wrapped rows into logical lines. Cannot be combined with
    /// `--cells`.
    #[usage(long, conflicts("--cells"))]
    pub(crate) unwrap: bool,

    #[usage(flatten)]
    pub(crate) to_cursor: ToCursorOpt,

    #[usage(flatten)]
    pub(crate) since: SinceAgentOpt,

    /// Read a whole session in one picture, its panes and the lines between
    /// them, as dense structured cells. `--cols` / `--rows` size the picture;
    /// no pane is resized. Needs a 2.0 server.
    #[usage(
        long,
        conflicts(
            "--cells",
            "--scrollback",
            "--tail",
            "--unwrap",
            "--to-cursor",
            "--since-agent"
        )
    )]
    pub(crate) rendered: bool,

    /// `text` is the default. `html` (inline-styled markup) and `vt`
    /// (re-playable escape sequences) render through the server's formatter,
    /// verbatim to stdout; `--json` emits the document with `rendered`
    /// populated.
    #[usage(
        long,
        value_enum,
        value_name = "FMT",
        conflicts("--cells", "--rendered", "--since-agent", "--to-cursor")
    )]
    pub(crate) format: Option<SnapshotFormat>,

    /// Write a document resource's content to this file, as `phux agent
    /// surface|doc snapshot --out` does; a pixel surface needs it. A
    /// terminal refuses it: its screen prints on stdout.
    #[usage(long, value_name = "FILE", conflicts("--rendered"))]
    pub(crate) out: Option<std::path::PathBuf>,

    /// Width of the picture for `--rendered`.
    #[usage(long, value_name = "COLS", default = "80", default_value_t = 80)]
    pub(crate) cols: u16,

    /// Height of the picture for `--rendered`.
    #[usage(long, value_name = "ROWS", default = "24", default_value_t = 24)]
    pub(crate) rows: u16,
}

/// Find text across every pane
#[derive(Debug, Args)]
#[usage(
    long_about = "Find text across every pane\n\n\
        Searches the screen and recent history of every pane this caller may \
        read, newest first: each line names the pane, its session, how many \
        lines up the match is, and the line. A pane the caller's key may not \
        observe is skipped. Each pane contributes at most 20 lines from its \
        last 10000 rows. The match is a case-sensitive substring, as \
        copy-mode search is. Exits 0 with a hit and 1 with none.",
    example = "phux search \"connection refused\"",
    example = "phux search --json --limit 5 panicked"
)]
pub(crate) struct SearchArgs {
    /// The text to find.
    #[usage(value_name = "PATTERN")]
    pub(crate) pattern: String,

    /// Print at most this many lines.
    #[usage(long, value_name = "N", default = "50", default_value_t = 50)]
    pub(crate) limit: usize,

    #[usage(flatten)]
    pub(crate) json: JsonOpt,
}

/// `phux snapshot --to-cursor`.
#[derive(Debug, Clone, Copy, Args)]
pub(crate) struct ToCursorOpt {
    /// Drop the blank rows below the cursor, so the read ends at a shell's
    /// prompt. `--tail N` then counts its N rows back from there.
    #[usage(long)]
    pub(crate) to_cursor: bool,
}

/// `phux snapshot --since-agent`.
#[derive(Debug, Args)]
pub(crate) struct SinceAgentOpt {
    /// Read only what the pane printed after its current agent registered:
    /// all of it, or what `--scrollback` or `--tail` bounds. Refused when no
    /// agent is registered in the pane.
    #[usage(long)]
    pub(crate) since_agent: bool,
}

/// Block until a pane meets a condition.
#[derive(Debug, Args)]
#[usage(
    about = "Block until a pane meets a condition",
    long_about = "Block until a pane meets a condition\n\n\
            Polls the side-effect-free screen read, so it needs no shell \
            integration. Exits 0 when the condition is met and 124 when \
            `--timeout` expires first. Omit TARGET for the \
            most-recently-focused session. Soft-wrapped rows are joined \
            before matching.\n\n\
            A TARGET naming an accessibility tree or a text document by `@N` \
            or `^key` waits on its text instead and needs `--until` or \
            `--regex`; a binary document or a surface is refused (exit 2), \
            and a document that closes before it matches exits 1.\n\n\
            A bare `--tail` reads the next word as N, so spell N out when \
            TARGET follows it.",
    example = "phux wait --until \"BUILD SUCCESSFUL\" build",
    example = "phux wait --regex \"test result: (ok|FAILED)\" --output-only build",
    example = "phux wait --idle 750 repl"
)]
pub(crate) struct WaitArgs {
    /// Target selector. Omit for the most-recently-focused session.
    #[usage(value_name = "TARGET", complete = crate::commands::completers::targets)]
    pub(crate) session: Option<String>,

    /// Succeed once any line contains this substring, including the echo
    /// of a command you just typed unless `--output-only` is given.
    #[usage(long, value_name = "TEXT", conflicts("--regex"))]
    pub(crate) until: Option<String>,

    /// Succeed once any single line matches this Rust regular expression.
    /// An invalid pattern is a usage error (exit 2).
    #[usage(long, value_name = "PATTERN")]
    pub(crate) regex: Option<phux_client::wait::MatchRegex>,

    /// Match only within the last N lines with content, reading that much
    /// history. Bare `--tail` uses 80; `--tail 0` uses all retained
    /// history, capped at 10000. Without it, only the viewport is read.
    // 80 and 10000 are `phux_core::screen::ROW_WINDOW_DEFAULT` and
    // `ROW_WINDOW_MAX`; `commands::wait`'s tests pin them together.
    #[usage(long, value_name = "N", num_args = 0..=1, default_missing = "80")]
    pub(crate) tail: Option<u32>,

    /// Ignore lines the shell marked as your own typed input. Needs a
    /// shell that marks its prompts (`phux config shell-integration`);
    /// with none, nothing is filtered and phux says so on stderr.
    #[usage(long)]
    pub(crate) output_only: bool,

    /// Succeed once the matched lines hold still for this long. A bare
    /// number is milliseconds. Default when neither `--until` nor `--regex`
    /// is given.
    #[usage(long, value_name = "DURATION")]
    pub(crate) idle:
        Option<crate::commands::duration::DurationArg<crate::commands::duration::Millis>>,

    /// Give up after this long (exit 124), counted from the start of the
    /// command. A bare number is seconds. The first read always gets at
    /// least 2s, so 0 checks the condition once. Default: wait forever.
    #[usage(long, value_name = "DURATION")]
    pub(crate) timeout: Option<crate::commands::duration::DurationArg>,

    #[usage(flatten)]
    pub(crate) json: JsonOpt,
}

/// Stream a pane's live events.
#[derive(Debug, Args)]
#[usage(
    about = "Stream a pane's events as they happen",
    long_about = "Stream a pane's events as they happen\n\n\
            Subscribes to the server's event stream and prints one event per line \
            (one JSON object with `--json`). The subscription neither attaches nor \
            resizes the pane. Omit TARGET for the most-recently-focused session.\n\n\
            `--all` follows the whole server instead: every pane's events, and \
            sessions and panes being created, renamed, moved and removed. Each \
            line names its pane, or `server` for a server-wide event.\n\n\
            `--clients` follows what each client shows instead: one \
            `client-view-changed` when it switches its session, tab or pane, and \
            when it shows nothing any more.\n\n\
            With no bounds the stream runs until EOF or Ctrl-C. `--until EVENT` \
            prints the first matching event and exits 0; `--timeout DURATION` exits \
            124; a stream the server closes before an `--until` event exits 1.\n\n\
            See also: `phux wait` blocks on a pane's screen, and `phux on` runs a \
            command for each event.",
    example = "phux watch build",
    example = "phux watch --json @7",
    example = "phux watch --until asked --timeout 120 reviewer",
    example = "phux watch --all --json | jq -c 'select(.event == \"asked\")'",
    example = "phux watch --clients --json"
)]
pub(crate) struct WatchArgs {
    /// Target selector. Omit for the most-recently-focused session.
    #[usage(value_name = "TARGET", complete = crate::commands::completers::targets)]
    pub(crate) session: Option<String>,

    /// Follow every pane and session on the server instead of one pane.
    #[usage(long, conflicts("session"))]
    pub(crate) all: bool,

    /// Follow which session, tab and pane each client shows.
    #[usage(long, conflicts("session", "--all"))]
    pub(crate) clients: bool,

    /// Exit 0 as soon as an event with this name arrives. Repeatable. The
    /// names are the ones this stream prints, such as `agent_state`,
    /// `asked`, `bell`, `command_finished`, `idle`, and `pane_closed`.
    /// Server-wide events such as `session_created` and `session_renamed`
    /// need `--all`. An unrecognized name, or a server-wide one without
    /// `--all`, is a usage error (exit 2). `client-view-changed` needs
    /// `--clients`, which has no other.
    #[usage(long, value_name = "EVENT")]
    pub(crate) until: Vec<String>,

    /// Give up after this long (exit 124). A bare number is seconds.
    /// Subscribing always gets at least 2s. Default: stream until Ctrl-C
    /// (exit 0); a server that stops or restarts ends the watch with exit 1.
    #[usage(long, value_name = "DURATION")]
    pub(crate) timeout: Option<crate::commands::duration::DurationArg>,

    /// Resume from the cursor a previous run printed as its last stderr
    /// line: events the server still holds since then are replayed first.
    #[usage(long, value_name = "CURSOR")]
    pub(crate) after: Option<String>,

    #[usage(flatten)]
    pub(crate) json: JsonOpt,
}

/// Run a local command on each matching live pane event
#[derive(Debug, Args)]
#[usage(
    long_about = "Run a local command on each matching live pane event\n\n\
        Pass the command as argv after `--`; phux does not invoke a shell. \
        Each invocation gets one `phux watch --json` line on stdin and has 30 seconds \
        to finish. Commands run one at a time with only PATH inherited. A gap, \
        disconnect, or command failure stops the subscription.",
    example = "phux on bell --target @7 -- ./notify 'build pane'",
    example = "phux on command_finished --target build -- say done"
)]
pub(crate) struct OnArgs {
    /// Exact journal event name from `phux watch`; metadata, gap notices
    /// and server-wide events (`phux watch --all`) are not dispatched.
    #[usage(value_name = "EVENT")]
    pub(crate) event: String,

    /// Target selector. Omit for the most-recently-focused session.
    #[usage(long, value_name = "TARGET", complete = crate::commands::completers::targets)]
    pub(crate) target: Option<String>,

    /// The executable and its literal arguments.
    #[usage(value_name = "COMMAND", double_dash = "required", required)]
    pub(crate) command: Vec<std::ffi::OsString>,
}
