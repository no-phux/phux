//! Plugin-only grammar, kept separate from unrelated settings commands.
use usage::Subcommands;

/// `phux plugin <action>` — local plugin registry lifecycle.
#[derive(Debug, Subcommands)]
pub(crate) enum PluginAction {
    /// List configured plugins with independent package and runtime health
    #[usage(alias = "ls")]
    List {
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Inspect common configured, package, frontend and server observations
    ///
    /// Unreachable observers remain unknown. Installed code and valid manifests
    /// never prove another client's native contributions are active.
    Inspect {
        /// Plugin id or exact configured manifest path. Omit to inspect all rows.
        name: Option<String>,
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
        /// Use legacy package/state only for an unmanaged direct-script root.
        #[usage(long)]
        default_for_script: bool,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Remove a plugin: unlink it and forget its install
    ///
    /// Drops its `[[plugins]]` entry from `config.toml` and its
    /// `plugins.lock` entry, so `update` and `restore` stop fetching it, and
    /// asks a running server to stop its sidecars and Lua scripts. Installed
    /// revisions stay on disk, as old revisions do after an update; `install`
    /// brings it back. A plugin `link` registered is only unlinked.
    // `rm` is the registry alias spelling. A code comment, not a doc
    // comment: `help_inventory` keeps policy ids out of `--help`.
    #[usage(visible_aliases = ["rm"])]
    Remove {
        /// Plugin id from its manifest.
        id: String,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Unregister a plugin from `config.toml`, keeping its install
    ///
    /// `update` and `restore` still fetch an installed plugin; `remove`
    /// forgets it.
    Unlink {
        /// Plugin id from its manifest.
        id: String,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Enable a configured plugin by id, or a built-in one by name
    Enable {
        /// Plugin id from its manifest, or a `[builtin-plugins]` name.
        id: String,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Disable a configured plugin by id, or a built-in one by name
    Disable {
        /// Plugin id from its manifest, or a `[builtin-plugins]` name.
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
    /// `--startup` prints a sidecar's own log file instead of the run ring.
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
        #[usage(long, value_name = "ID", num_args = 0..=1, default_missing = "", conflicts("--failed"))]
        startup: Option<String>,
    },
}
