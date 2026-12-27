//! `phux agent app run NAME`: launch an application and mirror it from the
//! pane this runs in, until it quits (`docs/resource-kinds.md#applications`).
//! The helper itself is [`phux_producer::application`].

use super::surface::FrameOpts;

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
        /// Keep the app off your screen: a browser draws nothing on screen; on
        /// Linux any other app runs in its own headless sway display, which
        /// is mirrored whole and ends with the app.
        #[usage(long)]
        headless: bool,
        /// How long between captures and tree reads (each mirror's default
        /// when absent). A bare number is milliseconds.
        #[usage(long, value_name = "DURATION")]
        interval: Option<crate::commands::duration::DurationArg<crate::commands::duration::Millis>>,
        #[usage(flatten)]
        frames: FrameOpts,
        /// Print what would be launched and exit, launching nothing.
        #[usage(long)]
        dry_run: bool,
        /// The pane the documents bind to; this process's own pane when absent.
        #[usage(long, value_name = "PANE")]
        pane: Option<String>,
        /// Quit the app and exit once this process is gone, as the app that
        /// launched the helper passes its own.
        #[usage(long, value_name = "PID")]
        parent_pid: Option<u32>,
        /// Arguments for the application; they follow `--`.
        #[usage(trailing_var_arg)]
        args: Vec<String>,
    },
}

/// `phux agent display run`: a command with a private display.
#[derive(Debug, usage::Subcommands)]
pub(crate) enum DisplayAction {
    /// Run a command whose GUI apps open on a private display
    ///
    /// The command (your shell when none) gets `WAYLAND_DISPLAY` aimed at a
    /// socket phux owns, and no `DISPLAY`. The first GUI app to connect
    /// starts a headless sway, mirrored from this pane as a display surface;
    /// later apps share it. Nothing runs until then. The display ends with
    /// the command. Linux only; needs sway.
    Run {
        /// How long between captures. A bare number is milliseconds.
        #[usage(long, value_name = "DURATION")]
        interval: Option<crate::commands::duration::DurationArg<crate::commands::duration::Millis>>,
        #[usage(flatten)]
        frames: FrameOpts,
        /// The command and its arguments; they follow `--`.
        #[usage(trailing_var_arg)]
        command: Vec<String>,
    },
}
