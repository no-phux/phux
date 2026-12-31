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
/// Validates `phux-plugin.toml` and edits `[[plugins]]` entries. A
/// running server and its attached clients take up each change at once,
/// with the plugins' `[[startup]]` sidecars.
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
/// contribute more, and the desktop app's own are built in. `set` edits `[theme] name` in your config and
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
    /// List installed, plugin-provided and built-in themes; `*` marks the selected one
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
        #[usage(complete = crate::commands::completers::themes)]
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
        #[usage(complete = crate::commands::completers::themes)]
        name: Option<String>,

        /// A `colors.toml` to follow instead of a catalog name.
        #[usage(long, value_name = "PATH")]
        file: Option<std::path::PathBuf>,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Install a theme from a git URL or a local directory
    ///
    /// SOURCE is cloned with the system `git` (or copied) into the managed
    /// theme directory (`$XDG_DATA_HOME/phux/themes`, else
    /// `~/.local/share/phux/themes`) and must hold `colors.toml` at its
    /// root. A local file is converted: an `OpenCode` theme (`.json`, the
    /// terminal or the desktop kind), else a Ghostty theme. An `OpenCode`
    /// theme that draws both modes also installs `NAME-light`.
    /// Installing the same name again replaces it. Nothing in a theme is
    /// executed.
    Install {
        /// Git URL, local theme directory, or Ghostty or `OpenCode` theme file.
        #[usage(value_name = "SOURCE")]
        source: String,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Remove an installed theme by name
    ///
    /// A plugin-provided theme is refused here: disable the plugin instead.
    /// A built-in theme stays.
    #[usage(visible_aliases = ["rm"])]
    Remove {
        /// Catalog name.
        #[usage(complete = crate::commands::completers::themes)]
        name: String,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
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
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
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
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Print every key binding as `KEYS → what it does`, one per line
    ///
    /// The input Omarchy's `omarchy-menu-select` takes, so Super+Ctrl+K
    /// can show phux's keys in Omarchy's own menu.
    Keys,
}

#[path = "plugin.rs"]
mod plugin;
pub(crate) use plugin::PluginAction;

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

/// Run Lua configuration, plugins, and scripts
///
/// phux runs Lua: an `init.lua` that binds keys and defines actions, the
/// plugins it loads, and scripts. Lua written for Rex runs here as it is.
/// Attached clients load `init.lua` beside `config.toml` by default. Set
/// `[lua] init` in `config.toml` to choose another file. Relative paths
/// start in that directory. `--config FILE` overrides both for one command.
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
    /// Print Lua Language Server definitions for Rex and the phux API
    ///
    /// Run `phux lua types > rex.d.lua` in your Lua workspace. This command
    /// works without a server or Lua configuration.
    Types {
        /// Check the file against current definitions. Exits 1 on drift.
        #[usage(long, value_name = "FILE")]
        check: Option<std::path::PathBuf>,
    },

    /// Load the Lua configuration and report what it found
    ///
    /// Counts declarations and reports warnings and errors. Exits 1 if the
    /// file has errors. For lists, run `phux lua actions` and `phux lua keymap`.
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
        example = "phux lua do -e 'return assert(rex.call(\"session.list\"))' --json",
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
        #[usage(short = 's', long, value_name = "SESSION", complete = crate::commands::completers::sessions)]
        session: Option<String>,

        /// The pane the action or script applies to.
        #[usage(short = 'b', long, value_name = "PANE")]
        block: Option<String>,

        /// Hear events from every session, including later ones.
        #[usage(long)]
        all: bool,

        /// Stop hearing events after this long. A bare number is seconds.
        #[usage(long = "for", value_name = "DURATION")]
        run_for: Option<crate::commands::duration::DurationArg>,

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

    /// Run a plugin's `[[lua.scripts]]` event script until it stops
    ///
    /// The server starts this for each script a `phux-plugin.toml` declares
    /// and restarts it when it exits. The script hears every session,
    /// including later ones, and may reach only what `--capabilities`
    /// grants, plus reading the folder it runs in (the plugin's).
    #[usage(hide)]
    Script {
        /// The script's path.
        #[usage(value_name = "SCRIPT")]
        path: std::path::PathBuf,

        /// What it may reach, as `[lua.capabilities]` in JSON.
        #[usage(long, value_name = "JSON")]
        capabilities: Option<String>,
    },

    /// Run the Lua configuration for a client, over stdin and stdout
    ///
    /// The Blood desktop app starts this for each computer it shows. A line
    /// of JSON for each thing said (`commands/lua/serve.rs`).
    #[usage(hide)]
    Serve {
        /// The registered computer whose server the Lua calls.
        #[usage(long, value_name = "HOST")]
        host: Option<String>,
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
