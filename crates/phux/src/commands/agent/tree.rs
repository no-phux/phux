//! `phux agent tree open|publish|snapshot|follow`: the CLI over the
//! `AccessibilityTree` resource (`docs/resource-kinds.md`).
//!
//! - `open` takes the **parent pane**, the Terminal the producer runs in,
//!   and names the application the tree mirrors.
//! - `publish` replaces the tree's document from a file or stdin.
//! - `snapshot` prints the newest document and exits.
//! - `follow` prints every document as it arrives; `--until TEXT` exits as
//!   soon as a document contains `TEXT`, which is `phux wait` for an app.
//! - `click` activates one node (`click`).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::commands::{json_err, parse_selector, resolve_target};
use crate::exit_codes::{EXIT_FAILURE, EXIT_USAGE};

mod app_run;
pub(crate) mod click;
mod doc;
mod page;
mod print;
mod surface;
mod surface_standing;

pub(crate) use app_run::{AppAction, DisplayAction};
pub(crate) use doc::DocAction;
pub(crate) use page::PageAction;
pub(crate) use page::parse_key;
pub(crate) use print::print_document;
pub(crate) use surface::SurfaceAction;

#[derive(Debug, usage::Subcommands)]
pub(crate) enum TreeAction {
    /// Open a tree under the pane its producer runs in
    Open {
        /// The parent pane.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// The application the tree mirrors.
        #[usage(long, value_name = "APP")]
        app: String,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Replace the tree's document from a file, or stdin
    Publish {
        /// The tree.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// The document; stdin when absent.
        #[usage(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Print the tree's newest document, control characters shown as signs
    Snapshot {
        /// The tree.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Mirror a running application into a tree, until Ctrl-C: macOS
    /// Accessibility, or AT-SPI on Linux
    Mirror {
        /// The application: its process name on macOS (`Safari`), its AT-SPI
        /// name on Linux.
        app: String,
        /// The application's process id, instead of its name.
        #[usage(long, value_name = "PID")]
        pid: Option<u32>,
        /// The pane the tree binds to; this process's own pane when absent.
        #[usage(long, value_name = "PANE")]
        pane: Option<String>,
        /// How long between reads (default 500ms). A bare number is
        /// milliseconds.
        #[usage(long, value_name = "DURATION")]
        interval: Option<crate::commands::duration::DurationArg<crate::commands::duration::Millis>>,
        /// Deepest nesting to read (default 24).
        #[usage(long, value_name = "N")]
        depth: Option<usize>,
        /// Exit once this process is gone, as the app that launched the mirror passes its own.
        #[usage(long, value_name = "PID")]
        parent_pid: Option<u32>,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Activate one element by node, not pixel: `--node ID` or `--name TEXT`
    Click {
        #[usage(flatten)]
        args: click::ClickArgs,
    },
    /// Print every document as it arrives
    Follow {
        /// The tree.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// Stop as soon as a document contains this text.
        #[usage(long, value_name = "TEXT")]
        until: Option<String>,
        /// Give up after this long. A bare number is seconds.
        #[usage(long, value_name = "DURATION")]
        timeout: Option<crate::commands::duration::DurationArg>,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
}

/// The CLI the producers report through ([`phux_producer::Cli`]): this
/// binary's error contract, stdout, runtime, pane and target resolution.
/// Installed once before any verb runs.
pub(crate) struct ProducerCli;

impl phux_producer::Cli for ProducerCli {
    fn refuse(&self, refusal: &phux_producer::Refusal, json: bool) -> ExitCode {
        let phux_producer::Refusal {
            code,
            message,
            remedy,
            exit,
        } = refusal;
        json_err::Refusal::new(code, message.as_str(), remedy.as_str(), *exit).emit(json)
    }

    fn line(&self, args: std::fmt::Arguments<'_>) {
        crate::output::line(args);
    }

    fn fragment(&self, args: std::fmt::Arguments<'_>) {
        crate::output::fragment(args);
    }

    fn warn(&self, args: std::fmt::Arguments<'_>) {
        crate::output::diagnostic(crate::output::Severity::Warn, args);
    }

    fn runtime(&self) -> Result<tokio::runtime::Runtime, ExitCode> {
        crate::commands::cli_runtime()
    }

    fn own_terminal_id(&self) -> Option<u32> {
        crate::environment::own_terminal_id()
    }

    fn resolve<'a>(
        &'a self,
        socket: &'a Path,
        target: &'a str,
        verb: &'a str,
        json: bool,
    ) -> phux_producer::Resolving<'a> {
        Box::pin(resolve(socket, target, verb, json))
    }
}

// The producers' exit statuses are this binary's.
const _: () = assert!(phux_producer::EXIT_FAILURE == EXIT_FAILURE);
const _: () = assert!(phux_producer::EXIT_USAGE == EXIT_USAGE);

/// Resolve `target` to a resource, or report why not.
pub(super) async fn resolve(
    socket_path: &std::path::Path,
    target: &str,
    verb: &str,
    json: bool,
) -> Result<phux_protocol::ids::ResourceId, ExitCode> {
    let selector = parse_selector(Some(target), json)?;
    resolve_target(socket_path, &selector, verb)
        .await
        .map_err(|refusal| refusal.emit(json))
}
