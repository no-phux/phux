//! The `Panes` verbs that place, move, and label panes.

use crate::commands::{JsonOpt, SpawnSplit, resize};
use usage::{Args, Subcommands};

/// Create a pane without attaching
///
/// With `--target`, the server creates and places the pane atomically
/// beside a split leaf. `--session NAME` opens a new tab in that session,
/// even if it is empty. Without a placement flag, spawn uses the parent
/// pane's session when known, or the most recently active session.
/// The new pane's id prints to stdout. `--satellite NAME` on a
/// hub routes the spawn to that linked machine and prefixes the id with
/// its host. Does not auto-start a server.
#[derive(Debug, Args)]
#[usage(
    example = "phux spawn -- htop",
    example = "phux spawn --session work -- htop",
    example = "phux spawn --target work:1.0 --split vertical -- npm run dev",
    example = "phux spawn --json -c /tmp"
)]
pub(crate) struct SpawnArgs {
    /// Route the spawn to a machine linked to this hub (a name from
    /// `phux host ls --role satellite`).
    #[usage(long, value_name = "NAME")]
    pub(crate) satellite: Option<String>,

    /// Existing local pane beside which to place the new pane.
    #[usage(long, value_name = "TARGET", complete = crate::commands::completers::targets, conflicts("--satellite"))]
    pub(crate) target: Option<String>,

    /// Open a new tab in this existing local session.
    #[usage(long, value_name = "NAME", conflicts("--target", "--satellite"))]
    pub(crate) session: Option<String>,

    /// Placement axis: `horizontal` stacks the panes, `vertical`
    /// places them side-by-side (requires `--target`).
    #[usage(long, value_enum, default = "horizontal", requires("--target"))]
    pub(crate) split: SpawnSplit,

    /// Fraction of the split retained by TARGET (requires `--target`).
    #[usage(
        long,
        default = "0.5",
        default_value_t = 0.5,
        requires("--target"),
        validate = "float(value) > 0 && float(value) < 1",
        validate_error = "ratio must be finite and strictly between 0 and 1"
    )]
    pub(crate) ratio: f32,

    /// Working directory for the new pane.
    #[usage(short = 'c', long = "cwd")]
    pub(crate) cwd: Option<String>,

    /// Keep the pane inspectable after its process exits, for this long
    /// (a bare number is seconds; bare `--retain`: the server's default),
    /// through `phux resource show` and `wait`. A placed pane (`--target`,
    /// `--session`) takes no DURATION: it keeps its exit as a record
    /// (`phux resource show ^KEY`); `defaults.retain-on-exit` keeps its screen.
    #[usage(long, value_name = "DURATION", num_args = 0..=1, default_missing = "0")]
    pub(crate) retain: Option<
        crate::commands::duration::DurationArg<
            crate::commands::duration::Secs,
            0,
            4_294_967_295_000,
        >,
    >,

    /// Make the spawn safe to retry: a repeat with the same key (32 hex
    /// digits) and the same request answers the first pane instead of
    /// spawning another.
    #[usage(long = "idempotency-key", value_name = "HEX32")]
    pub(crate) idempotency_key: Option<String>,

    /// The pane the new one is a child of, folded under it in lists;
    /// `none` for no parent. Default: the pane this runs in.
    #[usage(long, value_name = "PANE", conflicts("--satellite"))]
    pub(crate) parent: Option<String>,

    /// Run an application in the new pane instead of a command, mirrored
    /// into documents under the pane and quit when the pane is killed (as
    /// `phux agent app run NAME`). With `--satellite`, on that machine.
    #[usage(long, value_name = "NAME")]
    pub(crate) app: Option<String>,

    /// With `--app`, launch that browser on URL (default `about:blank`) with
    /// a fresh profile and mirror the page.
    #[usage(
        long,
        value_name = "URL",
        num_args = 0..=1,
        default_missing = "about:blank",
        requires("--app")
    )]
    pub(crate) browser: Option<String>,

    /// With `--app`, keep it off your screen: a browser draws
    /// nothing on screen; on Linux any other app gets its own headless display.
    #[usage(long, requires("--app"))]
    pub(crate) headless: bool,

    /// Give the pane a private display (Linux): GUI apps its command starts
    /// open on a headless sway mirrored from the pane, not on your screen.
    /// The display starts only when an app connects.
    #[usage(long, conflicts("--app"))]
    pub(crate) display: bool,

    #[usage(flatten)]
    pub(crate) json: JsonOpt,

    /// Command (and arguments) to run instead of the default shell.
    /// Must follow `--`: `phux spawn -- htop`.
    #[usage(trailing_var_arg)]
    pub(crate) command: Vec<String>,
}

/// Insert an existing pane into a layout
///
/// Both selectors must each resolve to exactly one local pane in the same
/// session. This command does not spawn: create `NEW_PANE` first with
/// `phux spawn`, then insert it. Omitted direction defaults horizontal.
#[derive(Debug, Args)]
#[usage(
    example = "phux insert-pane work:1.0 @9",
    example = "phux insert-pane --split vertical --ratio 0.3 @7 @9"
)]
pub(crate) struct InsertPaneArgs {
    /// Existing layout leaf beside which `NEW_PANE` is inserted.
    #[usage(complete = crate::commands::completers::targets)]
    pub(crate) target: String,
    /// Already-created pane to insert; no implicit spawn occurs.
    pub(crate) new_pane: String,
    /// Split axis: `horizontal` stacks the panes, `vertical` places
    /// them side-by-side.
    #[usage(long, value_enum, default = "horizontal")]
    pub(crate) split: SpawnSplit,
    /// Fraction assigned to TARGET; must be strictly between 0 and 1.
    #[usage(
        long,
        default = "0.5",
        default_value_t = 0.5,
        validate = "float(value) > 0 && float(value) < 1",
        validate_error = "ratio must be finite and strictly between 0 and 1"
    )]
    pub(crate) ratio: f32,
    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,
}

/// Move a pane into another session, or beside another pane
///
/// When DEST names a session, SOURCE joins it as a pane and keeps its
/// process, scrollback, and id; it is not placed in the destination's
/// layout. Otherwise DEST is a pane and SOURCE is inserted beside it,
/// crossing sessions when needed.
#[derive(Debug, Args)]
#[usage(
    example = "phux mv @7 review",
    example = "phux mv --split vertical @7 work:0.1"
)]
pub(crate) struct MvArgs {
    /// Pane to move.
    pub(crate) source: String,
    /// Destination session, or the pane to place SOURCE beside.
    pub(crate) dest: String,
    /// Split axis beside a destination pane: `horizontal` stacks the
    /// panes, `vertical` places them side-by-side.
    #[usage(long, value_enum, default = "horizontal")]
    pub(crate) split: SpawnSplit,
    /// Fraction assigned to a destination pane; must be strictly between
    /// 0 and 1.
    #[usage(
        long,
        default = "0.5",
        default_value_t = 0.5,
        validate = "float(value) > 0 && float(value) < 1",
        validate_error = "ratio must be finite and strictly between 0 and 1"
    )]
    pub(crate) ratio: f32,
    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,
}

/// Swap two panes in a layout
///
/// Both selectors must each resolve to exactly one local pane. Split
/// geometry is preserved and attached clients retain their local focus.
#[derive(Debug, Args)]
#[usage(
    example = "phux swap-pane work:0.0 work:0.1",
    example = "phux swap-pane @7 @9"
)]
pub(crate) struct SwapPaneArgs {
    /// First pane selector.
    pub(crate) first: String,
    /// Second pane selector.
    pub(crate) second: String,
    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,
}

/// Set a pane's grid size, with no TTY.
#[derive(Debug, Args)]
#[usage(
    about = "Set a pane's grid size",
    long_about = "Set a pane's grid size\n\n\
            Names one pane and gives it an exact cell geometry, without \
            attaching or a TTY. Under the default `window-size = \"smallest\"` \
            policy the next attach, detach, or resize of a client's terminal \
            recomputes the size; \
            set `window-size = \"manual\"` when an explicit size must hold. \
            The verb reads the server's real size back and exits nonzero if \
            it is not the one you asked for.",
    example = "phux resize demo 120x40",
    example = "phux resize --json @7 200x50"
)]
pub(crate) struct ResizeArgs {
    /// Target selector: session, session:tab, session:tab.pane,
    /// @id, or `.` (focused). `=` is unsupported by headless commands.
    #[usage(complete = crate::commands::completers::targets)]
    pub(crate) target: String,

    /// New grid size, e.g. 120x40. Both axes are whole numbers of
    /// cells and at least 1.
    #[usage(value_name = "COLSxROWS")]
    pub(crate) geometry: resize::Geometry,

    #[usage(flatten)]
    pub(crate) json: JsonOpt,
}

/// Create and place panes from JSON; read creation receipts
///
/// Always returns versioned JSON. Creation commits the pane's session,
/// placement, and launch together; a receipt is not process or task
/// completion.
#[derive(Debug, Args)]
#[usage(
    example = "phux terminal run --session work -- cargo test",
    example = "phux terminal run --session work --timeout 60 -- make check"
)]
pub(crate) struct TerminalArgs {
    #[usage(subcommand)]
    pub(crate) action: TerminalAction,
}

/// Discover and call this server's public operations
///
/// Results are JSON, except `list`, which prints a table unless `--json`.
/// Select a registered server with `--remote`, or use the local socket. This
/// does not start a server or enroll a new host. Discovery can display
/// operations this CLI does not yet know how to call.
#[derive(Debug, Args)]
#[usage(
    example = "phux api list",
    example = "phux api list --json",
    example = "phux api describe terminal.create",
    example = "phux api --remote mini list"
)]
pub(crate) struct ApiArgs {
    /// Registered phux host to connect to instead of the local server.
    #[usage(long, value_name = "HOST", complete = crate::commands::completers::hosts)]
    pub(crate) remote: Option<String>,
    #[usage(subcommand)]
    pub(crate) action: ApiAction,
}

#[derive(Debug, Subcommands)]
pub(crate) enum ApiAction {
    /// List the connected server's public operations
    ///
    /// Prints each operation's name and a one-line summary. `phux api
    /// describe NAME` prints one operation's full contract; `--json` prints
    /// every contract.
    List {
        /// Print only operation names, one per line.
        #[usage(short = 'q', long, conflicts("--json"))]
        quiet: bool,
        #[usage(flatten)]
        json: JsonOpt,
    },
    /// Read the full input, output, authorization, and recovery contract for one operation
    Describe {
        /// Public operation name.
        #[usage(value_name = "OPERATION")]
        operation: String,
    },
    /// Call a typed public operation without resolving names or changing focus
    Call {
        /// Public operation name.
        #[usage(value_name = "OPERATION")]
        operation: String,
        /// UTF-8 JSON input, up to 1 MiB. Use `-` to read from standard input.
        #[usage(long = "request-json", value_name = "JSON")]
        request_json: String,
    },
}

/// `phux terminal <action>` — the complete-intention terminal workflow.
#[derive(Debug, Subcommands)]
pub(crate) enum TerminalAction {
    /// Start argv directly in a new pane and wait for that exact execution
    Run(TerminalRunArgs),
    /// Recover a retained creation receipt without executing or retrying anything
    ///
    /// A missing receipt means unknown, not that the original request was refused.
    Operation {
        /// Original full durable destination session key.
        #[usage(long, value_name = "KEY")]
        session: String,
        /// Same key supplied to terminal create.
        #[usage(long = "idempotency-key", value_name = "HEX32")]
        idempotency_key: String,
        /// Read the receipt on a registered remote owner.
        #[usage(long, value_name = "HOST", complete = crate::commands::completers::hosts)]
        remote: Option<String>,
    },
    /// Create, place, and start a pane from one strict JSON intention
    ///
    /// Use `api describe terminal.create` for the complete nested request schema.
    /// Argv runs in a new process, never by typing into an existing shell.
    /// The pane and its finished execution remain until it is removed.
    Create {
        /// JSON intention containing `idempotency_key`, session and optional argv/cwd/env/name/placement.
        #[usage(long = "request-json", value_name = "JSON")]
        request_json: String,
    },
}

/// Start argv directly in a new pane and wait for that exact execution
///
/// No shell input and no focus selection. Waits by default. Prints a JSON result, then returns the child's exit status
/// (128 plus signal if signaled). The JSON result distinguishes a child exit
/// from a phux timeout, failed launch, or unknown outcome.
#[derive(Debug, Args)]
pub(crate) struct TerminalRunArgs {
    /// Full durable session key (with optional ^), or an exact session name.
    #[usage(long, value_name = "KEY_OR_NAME")]
    pub(crate) session: String,

    /// Use a registered remote owner instead of the local socket.
    #[usage(long, value_name = "HOST", complete = crate::commands::completers::hosts)]
    pub(crate) remote: Option<String>,

    /// Absolute directory on the owner. Defaults to the session's recorded directory.
    #[usage(long, short = 'c', value_name = "DIR")]
    pub(crate) cwd: Option<String>,

    /// Bound the wait after the creation receipt, from 1s to 1h. A bare
    /// number is seconds.
    #[usage(long, value_name = "DURATION", default = "10m")]
    pub(crate) timeout: crate::commands::duration::SecondToHour,

    /// Caller-generated operation key, or one generated and returned by phux.
    #[usage(long, value_name = "HEX32")]
    pub(crate) idempotency_key: Option<String>,

    /// Program and literal arguments. Use `--` before the program.
    #[usage(value_name = "ARGV", trailing_var_arg = true)]
    pub(crate) argv: Vec<String>,
}

/// Inspect a resource or wait for its process to exit
///
/// `show` reads one resource's record. `wait` blocks until its process
/// ends (exit 0), reports one already gone (exit 1), or gives up at
/// `--timeout` (exit 124), and prints a cursor that resumes it. `methods`
/// lists what the resource answers. None of them attaches or resizes.
#[derive(Debug, Args)]
#[usage(
    example = "phux resource show @7",
    example = "phux resource wait --timeout 60 @7",
    example = "phux resource methods @7"
)]
pub(crate) struct ResourceArgs {
    #[usage(subcommand)]
    pub(crate) action: ResourceAction,
}

/// Read and write pane tags (address them with #tag)
///
/// Tags are freeform strings attached to panes. Once a pane is tagged,
/// the `#tag` selector addresses every pane carrying that tag — e.g.
/// `phux kill #build`, `phux send-keys #web C-c`. A command that reads one
/// pane (`snapshot`, `wait`) refuses a tag on several.
#[derive(Debug, Args)]
#[usage(
    example = "phux tag add @7 build",
    example = "phux tag ls work",
    example = "phux tag rm @7 build"
)]
pub(crate) struct TagArgs {
    #[usage(subcommand)]
    pub(crate) action: TagAction,
}

/// `phux resource <action>` — one resource's record, its methods, and a
/// resumable wait on its exit.
#[derive(Debug, Subcommands)]
pub(crate) enum ResourceAction {
    /// List durable resources in a session, including headless processes
    List {
        /// Full destination session key.
        #[usage(long, value_name = "KEY")]
        session: String,
    },
    /// Read or wait for one exact durable execution; outputs JSON
    Execution {
        /// Exact execution identity and optional `timeout_secs` as a JSON object.
        #[usage(long, value_name = "JSON")]
        request_json: String,
        /// Read from a registered remote host instead of the local socket.
        #[usage(long, value_name = "HOST", complete = crate::commands::completers::hosts)]
        remote: Option<String>,
    },

    /// Show one resource: kind, lifecycle, exit, process, tags, agent
    ///
    /// Prints `key: value` lines, or with `--json` the stable document.
    /// `controller` is the connection that last typed into a pane, or
    /// `null`. `ports` lists the TCP ports the pane's processes listen on;
    /// its `pid` may be seconds stale: never signal it.
    Show {
        #[usage(flatten)]
        json: JsonOpt,

        /// Target selector. A direct id (`@N`, `host/@N`) is read as given.
        /// Omit it inside a pane to show that pane (`$PHUX_TERMINAL_ID`);
        /// elsewhere the default is the most-recently-focused pane.
        #[usage(value_name = "TARGET", complete = crate::commands::completers::targets)]
        target: Option<String>,
    },

    /// Wait until a resource's process exits
    ///
    /// Exit 0 when it exited, 1 when it is gone (closed unretained, or
    /// never existed), 124 at `--timeout`, 2 for a bad argument. `--json`
    /// carries the exit status or signal and a `cursor` for `--after`.
    Wait {
        /// Give up after this long (exit 124), counted from the start of the
        /// command. A bare number is seconds. Default: wait forever.
        #[usage(long, value_name = "DURATION")]
        timeout: Option<crate::commands::duration::DurationArg>,

        /// Resume from the cursor a previous `resource wait` or `watch`
        /// printed: a close the server still holds is replayed instead of
        /// read as gone. A cursor from another server run is ignored.
        #[usage(long, value_name = "CURSOR")]
        after: Option<String>,

        #[usage(flatten)]
        json: JsonOpt,

        /// Target selector. A direct id (`@N`) is used as given, so a
        /// resource that already exited can still be waited on.
        #[usage(value_name = "TARGET", complete = crate::commands::completers::targets)]
        target: String,
    },

    /// List the methods a resource answers on this server
    ///
    /// Each method's verb, whether it changes state, and whether it is
    /// available here, with the reason when it is not. Listing a method
    /// grants nothing.
    Methods {
        #[usage(flatten)]
        json: JsonOpt,

        /// Target selector. A direct id (`@N`, `host/@N`) is read as given.
        #[usage(value_name = "TARGET", complete = crate::commands::completers::targets)]
        target: String,
    },
}

/// `phux tag <action>`: list and edit a pane's tags.
#[derive(Debug, Subcommands)]
pub(crate) enum TagAction {
    /// List the tags on each pane a selector resolves to
    #[usage(alias = "list")]
    Ls {
        /// Target selector (session, `session:tab`, `@id`, `.`, `#tag`).
        #[usage(complete = crate::commands::completers::targets)]
        target: String,

        #[usage(flatten)]
        json: JsonOpt,
    },

    /// Add one or more tags to each pane a selector resolves to
    Add {
        /// Target selector.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// Tags to add (the leading `#` is optional).
        #[usage(required)]
        tags: Vec<String>,

        #[usage(flatten)]
        json: JsonOpt,
    },

    /// Remove one or more tags from each pane a selector resolves to
    #[usage(alias = "remove")]
    Rm {
        /// Target selector.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// Tags to remove (the leading `#` is optional).
        #[usage(required)]
        tags: Vec<String>,

        #[usage(flatten)]
        json: JsonOpt,
    },
}
