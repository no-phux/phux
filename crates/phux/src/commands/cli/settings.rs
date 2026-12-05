//! `phux config`, `phux plugin`, and `phux theme`.

use crate::commands::config_action;
use usage::{Args, Subcommands};

/// Inspect, scaffold, and reload the config file
///
/// Defaults ship in the binary and your `config.toml` is a sparse overlay
/// on top. These subcommands never touch a running server, except
/// `reload`, which signals attached clients to re-read their config.
#[derive(Debug, Args)]
#[usage(
    example = "phux config check",
    example = "phux config show",
    example = "phux config reload",
    example = "phux config init"
)]
pub(crate) struct ConfigArgs {
    #[usage(subcommand)]
    pub(crate) action: config_action::ConfigAction,
}

/// Manage plugin manifests in the config
///
/// Validates `phux-plugin.toml` and edits `[[plugins]]` entries. `enable`
/// and `disable` also signal a running server to start or stop that
/// plugin's `[[startup]]` sidecars.
#[derive(Debug, Args)]
#[usage(
    example = "phux plugin list",
    example = "phux plugin new my-plugin",
    example = "phux plugin validate"
)]
pub(crate) struct PluginArgs {
    #[usage(subcommand)]
    pub(crate) action: PluginAction,
}

/// Install, list, and select colour themes
///
/// A theme is a directory holding an Omarchy-schema `colors.toml`.
/// Installed themes live under the phux data dir; enabled plugins may
/// contribute more. `set` edits `[theme] name` in your config and
/// signals attached clients to repaint; everything else is local.
#[derive(Debug, Args)]
#[usage(
    example = "phux theme list",
    example = "phux theme set tokyo-night",
    example = "phux theme show"
)]
pub(crate) struct ThemeArgs {
    #[usage(subcommand)]
    pub(crate) action: ThemeAction,
}

/// `phux theme <action>` — the theme catalog.
#[derive(Debug, Subcommands)]
pub(crate) enum ThemeAction {
    /// List installed and plugin-provided themes; `*` marks the selected one
    #[usage(alias = "ls")]
    List {
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Show a theme's resolved colours, or the selected theme's when NAME
    /// is omitted
    ///
    /// Prints the mode, every semantic colour after the fallback cascade,
    /// the palette-0..15 mapping, and the foreground-on-background contrast
    /// ratio.
    Show {
        /// Catalog name. Omit for the theme `config.toml` selects.
        name: Option<String>,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Select a theme: write `[theme] name` (or `file`) and signal a reload
    ///
    /// With NAME, the catalog entry must exist and load. With `--file`, any
    /// `colors.toml` path is accepted (`~/` expands). The other key is
    /// removed so exactly one selects.
    Set {
        /// Catalog name (see `phux theme list`).
        name: Option<String>,

        /// A `colors.toml` to follow instead of a catalog name.
        #[usage(long, value_name = "PATH")]
        file: Option<std::path::PathBuf>,
    },

    /// Install a theme from a git URL or a local directory
    ///
    /// SOURCE is cloned with the system `git` (or copied) into the managed
    /// theme directory (`$XDG_DATA_HOME/phux/themes`, else
    /// `~/.local/share/phux/themes`) and must hold `colors.toml` at its
    /// root. A local file is read as a Ghostty theme and converted.
    /// Installing the same name again replaces it. Nothing in a theme is
    /// executed.
    Install {
        /// Git URL, local theme directory, or Ghostty theme file.
        #[usage(value_name = "SOURCE")]
        source: String,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Remove an installed theme by name
    ///
    /// A plugin-provided theme is refused here: disable the plugin instead.
    #[usage(visible_aliases = ["rm"])]
    Remove {
        /// Catalog name.
        name: String,
    },
}

/// Fit phux into an Omarchy desktop
///
/// `setup` makes phux at home on Omarchy (<https://omarchy.org>): its keys
/// match Omarchy's tmux config, its colours follow the Omarchy theme,
/// Super+Ctrl+Return opens it, and its server starts with the desktop
/// session. `remove` undoes all of it; your own config.toml keeps winning.
#[derive(Debug, Args)]
#[usage(
    example = "phux omarchy setup --dry-run",
    example = "phux omarchy setup",
    example = "phux omarchy status"
)]
pub(crate) struct OmarchyArgs {
    #[usage(subcommand)]
    pub(crate) action: OmarchyAction,
}

/// `phux omarchy <action>` — the Omarchy desktop integration.
#[derive(Debug, Subcommands)]
pub(crate) enum OmarchyAction {
    /// Put phux in place on this Omarchy desktop
    ///
    /// Safe to run again. Installs and selects a distro layer with
    /// Omarchy's tmux keys, follows Omarchy's current theme unless your
    /// config picks one, adds a theme hook, and adds marked blocks to
    /// `~/.config/hypr/bindings.lua` and `autostart.lua`. Text outside the
    /// marked blocks is never touched.
    Setup {
        /// Print what would change without writing anything.
        #[usage(long)]
        dry_run: bool,
    },

    /// Show which parts of the Omarchy integration are in place
    Status {
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Undo `setup`: restore the previous distro and theme selection
    ///
    /// Also deletes the hook, the layer, and the marked Hyprland blocks.
    Remove {
        /// Print what would change without writing anything.
        #[usage(long)]
        dry_run: bool,
    },

    /// Print every key binding as `KEYS → what it does`, one per line
    ///
    /// The input Omarchy's `omarchy-menu-select` takes, so Super+Ctrl+K
    /// can show phux's keys in Omarchy's own menu.
    Keys,
}

/// `phux plugin <action>` — local plugin registry lifecycle.
#[derive(Debug, Subcommands)]
pub(crate) enum PluginAction {
    /// List configured plugin manifests
    #[usage(alias = "ls")]
    List {
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Add or update a manifest entry in `config.toml`
    Link {
        /// Path to a `phux-plugin.toml` file, or a directory containing one.
        manifest: std::path::PathBuf,

        /// Register the plugin but leave it disabled.
        #[usage(long)]
        disabled: bool,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Write a minimal plugin directory
    ///
    /// NAME is the plugin id, the manifest `name` and, unless `--dir` is
    /// set, the directory created. The manifest declares one example
    /// action and one `pane-exit` hook. A directory that already contains
    /// files is refused. The result passes `phux plugin validate`.
    New {
        /// Plugin id. Also the manifest name and the default directory.
        #[usage(value_name = "NAME")]
        name: String,

        /// Directory to write. Created when missing. Refused when it
        /// exists and is not empty.
        #[usage(long, value_name = "PATH")]
        dir: Option<std::path::PathBuf>,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Fetch, build, validate, and link a plugin package
    ///
    /// REF is an existing local directory (copied), a local `.tar`,
    /// `.tar.gz`, or `.tgz` (extracted), a git URL (cloned), or GitHub
    /// shorthand `owner/repo[/sub/dir]`. An existing local path wins over
    /// shorthand.
    ///
    /// Validated builds land in immutable revisions under
    /// `$XDG_DATA_HOME/phux/plugins` (else `~/.local/share/phux/plugins`).
    /// Config and `plugins.lock` select exact code; old revisions are retained.
    Install {
        /// Git URL, local path, or GitHub `owner/repo[/subdir]`.
        #[usage(value_name = "REF")]
        reference: String,

        /// Branch, tag, or full 40-character commit SHA (git sources only).
        /// A commit SHA is pinned.
        #[usage(long, value_name = "REV")]
        rev: Option<String>,

        /// Subdirectory of a git clone that holds `phux-plugin.toml`. An
        /// error when REF already names one.
        #[usage(long, value_name = "PATH")]
        subdir: Option<String>,

        /// Install and link the plugin but leave it disabled.
        #[usage(long)]
        disabled: bool,

        /// Run remote `[[build]]` steps without a confirmation prompt.
        /// Without it a git source with build steps asks on a terminal and
        /// refuses otherwise.
        #[usage(long)]
        yes: bool,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Re-fetch, rebuild, and revalidate installed plugins
    ///
    /// Re-fetches each source recorded in `plugins.lock` (all of them, or
    /// just NAME), reruns its `[[build]]` steps, revalidates the manifest,
    /// and publishes a new immutable revision. A branch update must descend
    /// from the recorded commit and a commit pinned with `--rev` stays,
    /// unless `--latest`. Config and lock point at the exact new revision;
    /// previous trees are retained, including unknown package-local user data.
    Update {
        /// Plugin id to update. Omit to update every installed plugin.
        name: Option<String>,

        /// Accept a rewritten history, or move off a commit pinned with `--rev`.
        #[usage(long)]
        latest: bool,

        /// Run changed remote `[[build]]` steps without a confirmation prompt.
        #[usage(long)]
        yes: bool,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Restore exact locked package content and config pointers
    ///
    /// Uses a retained immutable snapshot offline, or refetches and rebuilds
    /// only when source and built content match the locked digests. Never
    /// substitutes latest. A v1 lock adopts the retained legacy install;
    /// without it exact content is unavailable and restore refuses.
    Restore {
        /// Plugin id. Omit to restore every locked plugin.
        name: Option<String>,

        /// Approve remote build steps if reconstruction needs them.
        #[usage(long)]
        yes: bool,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Print/create private persistent state for a manifest
    StatePath {
        /// Manifest file or package directory.
        manifest: std::path::PathBuf,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Remove a configured plugin by id
    // `rm` / `remove` are the registry alias spellings. A code comment, not
    // a doc comment: `help_inventory` keeps policy ids out of `--help`.
    #[usage(visible_aliases = ["rm", "remove"])]
    Unlink {
        /// Plugin id from its manifest.
        id: String,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Enable a configured plugin by id
    Enable {
        /// Plugin id from its manifest.
        id: String,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Disable a configured plugin by id
    Disable {
        /// Plugin id from its manifest.
        id: String,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Validate one manifest, or every configured manifest when omitted
    Validate {
        /// Optional path to a `phux-plugin.toml` file or plugin directory.
        manifest: Option<std::path::PathBuf>,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Show recent plugin action and hook runs, oldest first
    ///
    /// Every plugin action and server hook run appends one record to a
    /// bounded log in the state directory (`plugin-runs.jsonl`): the newest
    /// 100 runs, each with its exit status, duration, and output tail.
    /// `--startup` prints a sidecar's own log file instead.
    Log {
        /// How many of the newest runs to show; 20 when omitted.
        /// With `--startup`, how many log lines to print; 200 when omitted.
        #[usage(short = 'n', long, value_name = "NUM")]
        limit: Option<u32>,

        /// Show only runs that did not exit 0.
        #[usage(long)]
        failed: bool,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,

        /// Print a `[[startup]]` sidecar log instead of the run ring: every
        /// sidecar, or the one ID names (a plugin id, a startup id, or
        /// `plugin-id/startup-id`).
        #[usage(
            long,
            value_name = "ID",
            num_args = 0..=1,
            default_missing = "",
            conflicts("--failed")
        )]
        startup: Option<String>,
    },
}

/// Have your coding agent bring your terminal keys into phux
///
/// Reads your tmux, zellij, Ghostty, herdr and Rex configs, translates
/// every key binding it can into phux config lines, and starts your agent
/// (claude, codex or opencode) with a prompt to write, check and reload
/// them and report what migrated. Inside a phux pane the agent opens in a
/// split; elsewhere in a new session named `migrate`. `--print` prints the
/// prompt instead.
#[derive(Debug, Args)]
#[usage(
    example = "phux migrate",
    example = "phux migrate --print",
    example = "phux migrate --agent codex --source tmux"
)]
pub(crate) struct MigrateArgs {
    /// The agent to start. Default: the one installed, or ask when there
    /// are several.
    #[usage(long, value_enum, value_name = "AGENT")]
    pub(crate) agent: Option<MigrateAgent>,

    /// Print the prompt and exit; start nothing.
    #[usage(long)]
    pub(crate) print: bool,

    /// Read only this source (repeatable). Default: every source found.
    #[usage(long, value_enum, value_name = "SOURCE")]
    pub(crate) source: Vec<MigrateSource>,

    /// The phux prefix to use, such as tmux's `C-b`. Default: ask when
    /// tmux's prefix differs from phux's; without a terminal, keep phux's.
    #[usage(long, value_name = "CHORD")]
    pub(crate) prefix: Option<String>,

    /// Mirror tmux as closely as phux allows: write its unbinds, and take
    /// its prefix unless `--prefix` says otherwise. Default: ask.
    #[usage(long)]
    pub(crate) advanced: bool,

    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,
}

/// A coding agent `phux migrate` can start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, usage::ValueEnum)]
pub(crate) enum MigrateAgent {
    Claude,
    Codex,
    Opencode,
}

/// A config `phux migrate` can read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, usage::ValueEnum)]
pub(crate) enum MigrateSource {
    Tmux,
    Zellij,
    Ghostty,
    Herdr,
    Rex,
}

/// Run Rex Lua configuration, plugins, and scripts
///
/// phux runs the Lua that Rex (<https://www.superlogical.com/rex>) runs: an
/// `init.lua` that binds keys and defines actions, the plugins it loads,
/// and scripts. The file is `--config`, else `[lua] init` in config.toml,
/// else `~/.config/phux/init.lua`. Attached clients load it themselves;
/// these subcommands check it and run its actions and scripts from a shell.
#[derive(Debug, Args)]
#[usage(
    example = "phux lua check",
    example = "phux lua actions",
    example = "phux lua do dev_layout file=app.log"
)]
pub(crate) struct LuaArgs {
    #[usage(subcommand)]
    pub(crate) action: LuaAction,
}

/// `phux lua <action>`.
#[derive(Debug, Subcommands)]
pub(crate) enum LuaAction {
    /// Load the Lua configuration and report what it found
    ///
    /// Runs the file top to bottom, as a client does when it loads it, and
    /// lists its actions, bindings, and every warning and error with the
    /// line that caused it. Exits 1 when the file has errors.
    Check {
        /// The file to load instead of the configured one.
        #[usage(long, value_name = "FILE")]
        config: Option<std::path::PathBuf>,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Perform an action from the Lua configuration, or run a Lua script
    ///
    /// A name without a slash that doesn't end in `.lua` is an action the
    /// configuration defines with `rex.action`. Anything else is a script
    /// path, `-` reads the script from stdin, and `-e` gives it inline. A
    /// script calls the same API as the configuration; its return value
    /// prints the way an action's result does.
    ///
    /// Arguments are KEY=VALUE pairs typed against the action's arguments,
    /// or a JSON object with `--args`. A script reads them from `rex.args`.
    /// A script that registers `rex.on` handlers or timers keeps running
    /// until it calls `rex.stop(CODE)`, `--for` passes, or the last session
    /// it hears ends.
    #[usage(
        name = "do",
        example = "phux lua do dev_layout file=app.log",
        example = "phux lua do ./layout.lua branch=main",
        example = "phux lua do -e 'return rex.call(\"session.list\")' --json",
        example = "phux lua do ~/.config/rex/init.lua --action dev_layout file=app.log"
    )]
    Do {
        /// The action, or the script's path (`-` for stdin).
        #[usage(value_name = "ACTION|SCRIPT")]
        target: Option<String>,

        /// KEY=VALUE arguments.
        #[usage(value_name = "KEY=VALUE")]
        pairs: Vec<String>,

        /// Run this Lua code as a script.
        #[usage(short = 'e', long = "eval", value_name = "CODE")]
        eval: Option<String>,

        /// Pass the arguments as a JSON object (`@FILE`, or `-` for stdin).
        #[usage(long = "args", value_name = "JSON")]
        args_json: Option<String>,

        /// Run the script, then the action it defines with this name.
        #[usage(short = 'a', long = "action", value_name = "NAME")]
        action: Option<String>,

        /// The session the action or script applies to.
        #[usage(short = 's', long, value_name = "SESSION")]
        session: Option<String>,

        /// The pane the action or script applies to.
        #[usage(short = 'b', long, value_name = "PANE")]
        block: Option<String>,

        /// Hear events from every session, including later ones.
        #[usage(long)]
        all: bool,

        /// Stop hearing events after this many seconds.
        #[usage(long = "for", value_name = "SECONDS")]
        run_for: Option<f64>,

        /// Exit at the first `rex.on` handler that fails.
        #[usage(long)]
        fail_fast: bool,

        /// The configuration file whose actions to use.
        #[usage(long, value_name = "FILE")]
        config: Option<std::path::PathBuf>,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// List the actions the Lua configuration defines
    Actions {
        /// The file to load instead of the configured one.
        #[usage(long, value_name = "FILE")]
        config: Option<std::path::PathBuf>,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// List the keys the Lua configuration binds, and how phux binds them
    Keymap {
        /// The file to load instead of the configured one.
        #[usage(long, value_name = "FILE")]
        config: Option<std::path::PathBuf>,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
}
