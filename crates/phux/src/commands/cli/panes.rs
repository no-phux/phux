//! The `Panes` verbs that place, move, and label panes.

use crate::commands::{JsonOpt, NotifyModeArg, Refused, SpawnSplit, resize};
use usage::{Args, Subcommands};

/// What `spawn --parent` says for no parent.
pub(crate) const NO_PARENT: &str = "none";

/// Create a pane without attaching
///
/// With `--target`, the server creates and places the pane atomically
/// beside a split leaf. `--session NAME` opens a new tab in that session,
/// even if it is empty. Without a placement flag, spawn uses the parent
/// pane's session when known, or the most recently active session.
/// The new pane's id prints to stdout. With `--satellite NAME`
/// on a hub it runs on that linked machine, in the session last shown
/// there, and `--target` says beside which pane it is shown here. Its id
/// then has the machine before it. Does not auto-start a server.
#[derive(Debug, Args)]
#[usage(
    example = "phux spawn -- htop",
    example = "phux spawn --session work -- htop",
    example = "phux spawn --target @7 --split vertical -- npm run dev",
    example = "phux spawn --satellite box --target @7 --split vertical",
    example = "phux spawn --notify off -- npm run watch",
    example = "phux spawn --parent @7 -- npm test",
    example = "phux spawn --json -c /tmp"
)]
pub(crate) struct SpawnArgs {
    /// Start it on a machine linked to this hub (a name from `phux host ls
    /// --role satellite`), and show it here beside `--target`.
    #[usage(long, value_name = "NAME")]
    pub(crate) satellite: Option<String>,

    /// Existing local pane beside which to place the new pane.
    #[usage(long, value_name = "TARGET", complete = crate::commands::completers::targets)]
    pub(crate) target: Option<String>,

    /// Open a new tab in this existing local session.
    #[usage(long, value_name = "NAME", complete = crate::commands::completers::sessions, conflicts("--target", "--satellite"))]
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
    /// through `phux resource show` and `wait`. Placed: also in its layout.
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

    /// The pane the new one counts as started by, `started_by` in
    /// `phux ls --json`; `none` for no pane. Default: the pane this runs in.
    /// Without `--target` or `--session`, the new pane is in its session.
    #[usage(long, value_name = "PANE", complete = crate::commands::completers::targets, conflicts("--satellite"))]
    pub(crate) parent: Option<String>,

    /// Open a desktop app as a tile; its arguments follow `--`. On Linux it
    /// has a screen of its own, on a Mac it is also on yours.
    #[usage(long, value_name = "NAME")]
    pub(crate) app: Option<String>,

    /// Show and use what is on the screen of that computer already: `screen`,
    /// or `screen:DP-1` for one of several. On a Mac use `screen:NUMBER`, counting from 1,
    /// or `PROGRAM` or `PROGRAM:TITLE` for what one program shows there, as `Safari:Docs`.
    /// A notice there says when somebody begins to look, and while it is used.
    #[usage(
        long,
        value_name = "SCREEN|PROGRAM[:TITLE]",
        conflicts("--app", "--display")
    )]
    pub(crate) window: Option<String>,

    /// With `--app`, open the web page at URL (default `about:blank`) in that
    /// browser, with a fresh profile.
    #[usage(
        long,
        value_name = "URL",
        num_args = 0..=1,
        default_missing = "about:blank",
        requires("--app")
    )]
    pub(crate) browser: Option<String>,

    /// With `--app`, keep it off your screen. On Linux it always is.
    #[usage(long, requires("--app"))]
    pub(crate) headless: bool,

    /// Put a screen of its own beside the new terminal (Linux): desktop apps that
    /// are started in it open there, not on your screen.
    #[usage(long, conflicts("--app"))]
    pub(crate) display: bool,

    /// What you hear of the pane, from its start: see `phux notify-mode`.
    /// Default: what its session is set to.
    #[usage(long, value_enum, value_name = "MODE")]
    pub(crate) notify: Option<NotifyModeArg>,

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
    example = "phux insert-pane @7 @9",
    example = "phux insert-pane --split vertical --ratio 0.3 @7 @9"
)]
pub(crate) struct InsertPaneArgs {
    /// Existing layout leaf beside which `NEW_PANE` is inserted.
    #[usage(complete = crate::commands::completers::targets)]
    pub(crate) target: String,
    /// Already-created pane to insert; no implicit spawn occurs.
    #[usage(complete = crate::commands::completers::targets)]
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

/// Move a pane or its tab beside a pane or to another session
///
/// When DEST names a session, SOURCE gets a tab of its own there, last in
/// its order, and keeps its process, scrollback, and id. Otherwise DEST is
/// a pane and SOURCE is inserted beside it, crossing sessions when needed.
///
/// With `--new-session` the session is made first, and DEST is its name;
/// without DEST it gets a name as `phux new` gives one.
#[derive(Debug, Args)]
#[usage(
    example = "phux mv @7 review",
    example = "phux mv --new-session @7 api",
    example = "phux mv --tab @7 review",
    example = "phux mv --split vertical @7 @9"
)]
pub(crate) struct MvArgs {
    /// Pane to move.
    pub(crate) source: String,
    /// Destination session, or the pane to place SOURCE beside.
    #[usage(required_unless = "--new-session")]
    pub(crate) dest: Option<String>,
    /// Make the destination session, named DEST.
    #[usage(long)]
    pub(crate) new_session: bool,
    /// Move the whole tab that SOURCE is in. DEST is then a session.
    #[usage(long)]
    pub(crate) tab: bool,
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
#[usage(example = "phux swap-pane @7 @9")]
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
    /// JSON requests of phux 1.x
    #[usage(hide)]
    Execution(Refused),

    /// Show one resource: kind, lifecycle, exit, process, tags, agent
    ///
    /// Prints `key: value` lines, or with `--json` the stable document.
    /// `last_typed_by` is the client that last typed into a pane, and
    /// `controller` the one that has its keyboard to itself, or `null`.
    /// `ports` lists the TCP ports the pane's processes listen on; its
    /// `pid` may be seconds stale: never signal it.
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

#[cfg(test)]
mod tests;
