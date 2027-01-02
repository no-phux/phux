use usage::Subcommands;

/// `phux config <action>` — local config inspection and scaffolding.
#[derive(Debug, Subcommands)]
pub(crate) enum ConfigAction {
    /// Bring tmux bindings and preferences into a native phux config layer
    ///
    /// Reads global options and key tables from an already running tmux,
    /// without sourcing files or changing either server. By default, prints
    /// TOML on stdout and a fidelity report on stderr. Unsupported bindings
    /// are never executed or silently replaced with a different phux action.
    /// This configures the terminal UI; desktop shortcuts are separate.
    /// To have your coding agent migrate from your config files instead, run
    /// `phux migrate`.
    ImportTmux {
        /// Read this tmux socket instead of tmux's current/default server.
        #[usage(long, value_name = "PATH")]
        tmux_socket: Option<std::path::PathBuf>,

        /// Save a new standalone TOML file; refuse to overwrite any file.
        #[usage(long, value_name = "PATH", conflicts = "--apply")]
        output: Option<std::path::PathBuf>,

        /// Install tmux-import.toml below your existing config layers.
        /// Existing phux settings win. Refuses to overwrite a previous import.
        /// Remove its extends entry to undo. Does not reload a running server.
        #[usage(long)]
        apply: bool,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Discover or switch distro layers without overwriting personal config
    ///
    /// Changes are local only; run `phux config reload` afterwards for running
    /// clients. Server startup settings apply on the next server start.
    Distro {
        #[usage(subcommand)]
        action: DistroAction,
    },
    /// Write a commented starter config to the canonical path
    ///
    /// The file is the shipped defaults, fully commented out: inert until
    /// you uncomment a line, so the binary's defaults stay authoritative.
    /// Refuses to overwrite an existing config unless `--force`.
    ///
    /// With `--distro`, the scaffold additionally carries one active
    /// `extends` line layering the named starter distribution (a bundled
    /// name like `starter`, or a path to a distro layer `.toml`) between
    /// the shipped defaults and your file.
    Init {
        /// Overwrite an existing config file instead of refusing.
        #[usage(long)]
        force: bool,

        /// Starter distribution to extend: a bundled name (resolved
        /// under `$PHUX_DISTROS_DIR`, the XDG data dir, or the repo
        /// checkout) or a path to a distro layer `.toml` / directory.
        #[usage(long, value_name = "NAME_OR_PATH")]
        distro: Option<String>,

        #[usage(flatten)]
        json: super::JsonOpt,
    },

    /// Print the snippet that makes a shell mark prompts and commands
    ///
    /// phux reads the marks a shell writes around its prompt and each
    /// command: `phux wait --output-only`, copy mode's "last command's
    /// output" key and the exit-code widget rely on them. This prints the
    /// snippet for zsh, bash or fish; it contacts no server and reads no
    /// config. Add the line for your shell to its startup file
    /// (`~/.zshrc`, `~/.bashrc`, or `config.fish`).
    #[usage(
        example = "eval \"$(phux config shell-integration zsh)\"",
        example = "eval \"$(phux config shell-integration bash)\"",
        example = "phux config shell-integration fish | source"
    )]
    ShellIntegration {
        /// The shell to print the snippet for: zsh, bash or fish.
        #[usage(value_enum, value_name = "SHELL")]
        shell: super::CompletionShell,
    },

    /// Print the resolved config path
    ///
    /// Pure path math: prints the path whether or not the file exists.
    /// `--json` prints `{"schema_version":1,"path":"...","exists":bool}`.
    Path {
        #[usage(flatten)]
        json: super::JsonOpt,
    },

    /// Validate the config and report every problem, with full key paths
    ///
    /// The loader already refuses an unknown key, but it names only the leaf
    /// field (`unknown field 'enabledd'`) and stops at the first one. This
    /// reports `sidebar.enabledd`, names the layer file that introduced it,
    /// and finds every problem in one pass — so a config with four typos
    /// takes one edit, not four.
    ///
    /// Exits 0 when clean, 1 when anything was found, and 2 when the check
    /// could not run (an unreadable or missing PATH, or malformed TOML), so
    /// it can gate a dotfiles CI run.
    Check {
        /// Config file to check. Defaults to the resolved config path, where
        /// a missing file is clean (shipped defaults apply); a PATH you name
        /// must exist.
        #[usage(value_name = "PATH")]
        path: Option<std::path::PathBuf>,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Print the effective config (shipped defaults + your overrides) as TOML
    ///
    /// With `--default`, print the shipped defaults verbatim
    /// instead, ignoring any user config. With `--layers`, print which
    /// layer of the `extends` stack set each effective key instead of
    /// the values. `[defaults.env]` values print as `<redacted>`.
    Show {
        /// Show the shipped defaults verbatim, not the merged result.
        #[usage(long, conflicts("--layers", "--json"))]
        default: bool,

        /// Attribute each effective key to the layer that set it
        /// (embedded defaults / `extends` layers / your config file).
        #[usage(long)]
        layers: bool,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long, requires = "layers")]
        json: bool,
    },

    /// List every key binding in effect and where it came from
    ///
    /// Shows the shipped defaults, your config and its `extends` layers, and
    /// enabled plugins' keys merged exactly as the terminal UI merges them.
    /// Prefix-table keys are printed after the prefix (`C-a z`). Bindings the
    /// UI would skip (a key that does not parse, an unknown action, a
    /// conflict) are listed as warnings on stderr.
    Keys {
        /// Only show bindings for this action, such as `split-pane`. An
        /// older name finds the action it stands for (`new-window` finds
        /// `new-tab`).
        #[usage(value_name = "ACTION")]
        action: Option<String>,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// List every setting with its value and the file that set it
    ///
    /// One row for each scalar setting and theme colour, as the terminal
    /// UI's Settings page shows them. `--json` adds what each one does, the
    /// values it accepts, its shipped default, and when a change applies.
    /// Tables and lists, such as key bindings, are not here: edit the file.
    Settings {
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Write one setting to your config file
    ///
    /// Checks VALUE against the setting and changes nothing when it does not
    /// fit. Everything else in the file stays as it is, comments included.
    /// Your file is the top layer, so the new value wins over an `extends`
    /// layer. Run `phux config reload` for running clients to apply it.
    #[usage(
        example = "phux config set sidebar.width 32",
        example = "phux config set defaults.shell /bin/zsh",
        example = "phux config set voice.transcriber 'whisper --stdin'"
    )]
    Set {
        /// The setting, as `phux config settings` prints it.
        #[usage(value_name = "KEY")]
        key: String,
        /// The new value, after `--` when it starts with a dash. A command is
        /// one argument, quoted as a shell would read it.
        #[usage(value_name = "VALUE", allow_negative_numbers)]
        value: String,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Remove one setting from your config file
    ///
    /// The value beneath shows through: an `extends` layer's, else the
    /// shipped default. The output names it. Layers are never edited.
    #[usage(example = "phux config unset sidebar.width")]
    Unset {
        /// The setting, as `phux config settings` prints it.
        #[usage(value_name = "KEY")]
        key: String,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// List, turn on, or turn off labs: the feature flags all of phux reads
    ///
    /// A lab is a feature that is off (or decided for you) until it is ready.
    /// Choices live under `[labs]` in config.toml, which the server, the
    /// terminal UI and the app all read, so one choice reaches every part that
    /// acts on the lab (its scope). Every client lists Labs. `developer`
    /// turns developer mode, observability for working on phux, on or off.
    #[usage(
        example = "phux config labs list",
        example = "phux config labs set predictive-echo on",
        example = "phux config labs developer on"
    )]
    Labs {
        #[usage(subcommand)]
        action: LabsAction,
    },

    /// List plugin manifests declared by `[[plugins]]`
    Plugins {
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// List configured agents, merged with live pane state when a server is
    /// running
    Agents {
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Re-read the layered config and apply it to the server and running
    /// clients in place
    ///
    /// Validates the config locally first (a broken file fails here, with
    /// the parse error, and nothing is signalled), then rings the
    /// `phux.config.reload/v1` doorbell on the server. The server re-reads
    /// hooks, plugins and the machines it links to, and every attached
    /// client re-reads its own config file and rebuilds keybindings, theme,
    /// and status bar, without restarting. Clients whose re-read fails keep
    /// their previous config. If the server refuses its re-read (for
    /// example a bad `[[satellites]]` entry) it keeps its running config,
    /// and this exits non-zero with the reason. Deliberately explicit — the
    /// config file is never watched.
    Reload {
        #[usage(flatten)]
        json: super::JsonOpt,
    },

    /// Execute one locally configured plugin action on this machine
    Run {
        /// Configured plugin id.
        plugin: String,

        /// Plugin-local action id.
        action: String,

        /// Give up after this long. A bare number is seconds. Omit to wait
        /// indefinitely.
        #[usage(long, value_name = "DURATION")]
        timeout: Option<crate::commands::duration::DurationArg>,

        /// Override the action cwd. Relative paths resolve under plugin root.
        #[usage(long, value_name = "PATH")]
        cwd: Option<std::path::PathBuf>,

        /// Explicit target facts as a JSON object; never selects or dials a server.
        #[usage(long, value_name = "JSON")]
        target_json: Option<String>,

        /// Application-specific action input as JSON.
        #[usage(long, value_name = "JSON")]
        input_json: Option<String>,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
}

/// Local distro selection; no server contact.
/// `phux config labs <action>`.
#[derive(Debug, Subcommands)]
pub(crate) enum LabsAction {
    /// Every lab with its state and scope, and whether developer mode is on
    List {
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Turn a lab on or off, or back to its default
    ///
    /// Writes `[labs] ID` in config.toml (`default` removes the key). A
    /// client-scoped lab applies on each client's next attach; a server one
    /// on `phux config reload` or the next server start.
    Set {
        /// The lab's id, as `phux config labs list` prints it.
        #[usage(value_name = "ID")]
        id: String,
        /// on, off, or default.
        #[usage(value_enum, value_name = "STATE")]
        state: LabState,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Turn developer mode on or off: observability such as the app's performance overlay
    Developer {
        /// on or off.
        #[usage(value_enum, value_name = "STATE")]
        state: Switch,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
}

/// What `phux config labs set` does to one lab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, usage::ValueEnum)]
pub(crate) enum LabState {
    /// Turn it on.
    On,
    /// Turn it off.
    Off,
    /// Remove the choice so the lab's default applies.
    Default,
}

/// On or off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, usage::ValueEnum)]
pub(crate) enum Switch {
    /// On.
    On,
    /// Off.
    Off,
}

#[derive(Debug, Subcommands)]
pub(crate) enum DistroAction {
    /// List bundled names in search precedence, sorted by name
    List {
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Show the selected managed distro, not arbitrary user extends layers
    Current {
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Validate and select a bundled name or a layer file/directory path
    ///
    /// Preserves comments, user overrides, and other extends entries.
    Use {
        /// A bundled name, or a path to a layer file or its directory.
        #[usage(value_name = "NAME_OR_PATH")]
        spec: String,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Remove only the managed distro entry, leaving personal config intact
    Off {
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
}
