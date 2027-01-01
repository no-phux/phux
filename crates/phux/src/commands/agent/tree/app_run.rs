//! `phux agent app run NAME`: open an application as a tile beside a pane.

/// `phux agent app run`: an application as resources.
#[derive(Debug, usage::Subcommands)]
pub(crate) enum AppAction {
    /// Open an application as a tile beside this pane
    ///
    /// As `phux spawn --app`. Killing the tile quits the application.
    Run {
        /// The application: its name on macOS (`TextEdit`), a command on
        /// Linux; with `--browser`, the browser (`chrome`,
        /// `chromium`, or a path).
        name: String,
        /// Open the web page at URL (default `about:blank`) in the browser NAME,
        /// with a fresh profile.
        #[usage(
            long,
            value_name = "URL",
            num_args = 0..=1,
            default_missing = "about:blank"
        )]
        browser: Option<String>,
        /// Print what would be launched and exit, launching nothing.
        #[usage(long)]
        dry_run: bool,
        /// The pane it opens beside; this process's own pane when absent.
        #[usage(long, value_name = "PANE", complete = crate::commands::completers::targets)]
        pane: Option<String>,
        /// Arguments for the application; they follow `--`.
        #[usage(trailing_var_arg)]
        args: Vec<String>,
    },
}
