//! `phux agent app run NAME`: launch an application and mirror it from the
//! pane this runs in, until it quits (`docs/resource-kinds.md#applications`).
//! The helper itself is [`phux_producer::application`].

use std::path::PathBuf;
use std::process::ExitCode;

use super::surface::{FrameFormat, FrameOpts};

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

pub(crate) fn run_app(action: &AppAction, socket: Option<PathBuf>) -> ExitCode {
    let AppAction::Run {
        name,
        browser,
        headless,
        interval,
        frames,
        dry_run,
        pane,
        parent_pid,
        args,
    } = action;
    // Pages are the high-frame-rate case and default to JPEG; window
    // mirrors stay PNG for clients that predate JPEG decoding.
    let default = if browser.is_some() {
        FrameFormat::Jpeg
    } else {
        FrameFormat::Png
    };
    let frames = match frames.resolve(false, default) {
        Ok(frames) => frames,
        Err(code) => return code,
    };
    phux_producer::application::run(phux_producer::application::Launch {
        name,
        browser: browser.as_deref(),
        headless: *headless,
        interval: interval.map(crate::commands::duration::DurationArg::millis),
        frames,
        dry_run: *dry_run,
        pane: pane.as_deref(),
        parent_pid: *parent_pid,
        args,
        socket,
    })
}
