//! `phux agent app run NAME`: launch an application and mirror it from the
//! pane this runs in, until it quits (`docs/resource-kinds.md#applications`).
//! The helper itself is [`phux_producer::application`].

/// `phux agent app run`: an application as resources.
#[derive(Debug, usage::Subcommands)]
pub(crate) enum AppAction {
    /// Launch an application and mirror it into this pane until it quits
    ///
    /// Killing the pane quits the app. `phux spawn --app` runs this in a new
    /// pane.
    Run {
        /// The application: its name on macOS (`TextEdit`), a command or a
        /// `.desktop` id on Linux; with `--browser`, the browser (`chrome`,
        /// `chromium`, or a path).
        name: String,
        /// Launch the browser NAME with a fresh profile and a debugging port,
        /// open URL (default `about:blank`), and mirror the page.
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
        /// The pane the documents bind to; this process's own pane when absent.
        #[usage(long, value_name = "PANE")]
        pane: Option<String>,
        /// Arguments for the application; they follow `--`.
        #[usage(trailing_var_arg)]
        args: Vec<String>,
    },
}
