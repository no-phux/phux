//! The producers behind `phux agent tree|surface|page|doc|app`: processes
//! that mirror an application, a window, a display or a browser page into
//! the `AccessibilityTree`, `PixelSurface` and `Document` resources of a
//! pane, and carry out the input intents viewers send back
//! (`docs/resource-kinds.md#producers`).
//!
//! - accessibility trees: macOS Accessibility (`mirror`), Linux AT-SPI
//!   (`mirror_atspi`);
//! - pixel surfaces: macOS `screencapture` (`surface_mirror`), wlroots
//!   `grim` and Wayland input (`surface_grim`, `surface_wayland`);
//! - browser pages over the `DevTools` Protocol (`page_mirror`);
//! - typed documents over a pipe, a folder or desktop notifications
//!   (`doc_producer`);
//! - an application launched and mirrored as one (`app`).
//!
//! Nothing starts it today: it speaks to a 1.x server only.
//!
//! The `phux` binary owns the verbs (argument parsing, output and wiring)
//! and installs the [`Cli`] this crate reports through.

#![forbid(unsafe_code)]
#![allow(
    clippy::print_stderr,
    reason = "a producer's progress and diagnostics go to its pane's stderr"
)]

use std::path::Path;
use std::process::ExitCode;

use phux_client::attach::connection::Connection;
use phux_client::tree::TreeError;
use phux_protocol::ids::ResourceId;

/// `println!` through the installed [`Cli`]'s stdout.
macro_rules! outln {
    ($($arg:tt)*) => {
        $crate::cli::line(::core::format_args!($($arg)*))
    };
}

/// `print!` through the installed [`Cli`]'s stdout.
macro_rules! out {
    ($($arg:tt)*) => {
        $crate::cli::fragment(::core::format_args!($($arg)*))
    };
}

/// A human warning through the installed [`Cli`].
macro_rules! warn {
    ($($arg:tt)*) => {
        $crate::cli::warn(::core::format_args!($($arg)*))
    };
}

mod app;
mod app_display;
mod app_launch;
mod cli;
mod clipboard;
#[cfg(target_os = "linux")]
mod display_run;
mod doc_folder;
mod doc_notifications;
mod doc_producer;
mod exit_codes;
mod json_err;
mod mirror;
#[cfg(any(target_os = "linux", test))]
mod mirror_atspi;
mod page_input;
mod page_mirror;
mod parent_watch;
mod redial;
pub mod surface;
#[cfg(any(target_os = "macos", target_os = "linux", test))]
mod surface_cadence;
#[cfg(any(target_os = "linux", test))]
mod surface_grim;
#[cfg(any(target_os = "linux", test))]
mod surface_grim_input;
#[cfg(any(target_os = "macos", target_os = "linux", test))]
mod surface_indicator;
mod surface_input;
mod surface_mirror;
mod surface_targets;
#[cfg(any(target_os = "linux", test))]
mod surface_wayland;

pub use cli::{Cli, Resolving, install};
pub use exit_codes::{EXIT_FAILURE, EXIT_USAGE};
pub use json_err::Refusal;
pub use parent_watch::exit_with;

/// `phux agent tree mirror`: an application's accessibility tree.
pub mod tree {
    pub use crate::mirror::{MirrorArgs, run_mirror};
}

/// `phux agent page mirror`: a browser page as a tree and a surface.
pub mod page {
    pub use crate::page_mirror::{MirrorArgs, run_mirror};
}

/// `phux agent doc serve|folder|notifications`: typed documents.
pub mod doc {
    pub use crate::doc_folder::run as folder;
    pub use crate::doc_notifications::run as notifications;
    pub use crate::doc_producer::serve;
}

/// `phux agent app run`: an application launched and mirrored.
/// `phux agent display run`: a command with a private display (Linux).
#[cfg(target_os = "linux")]
pub mod display {
    pub use crate::display_run::{DisplayRun, run};
}

pub mod application {
    pub use crate::app::{Launch, run};
}

/// The `--json` documents' schema version.
pub const SCHEMA_VERSION: u8 = 1;

/// Resolve `target` to a resource, or report why not.
pub(crate) async fn resolve(
    socket_path: &std::path::Path,
    target: &str,
    verb: &str,
    json: bool,
) -> Result<ResourceId, ExitCode> {
    cli::resolve(socket_path, target, verb, json).await
}

/// The pane a mirror binds to: `pane` when given, else the pane this process
/// runs in (the injected `PHUX_TERMINAL_ID`), or report why there is none.
pub(crate) async fn mirror_pane(
    socket_path: &std::path::Path,
    pane: Option<&str>,
    verb: &str,
    json: bool,
) -> Result<ResourceId, ExitCode> {
    if let Some(target) = pane {
        return resolve(socket_path, target, verb, json).await;
    }
    cli::own_terminal_id()
        .map(ResourceId::local)
        .ok_or_else(|| {
            json_err::Refusal::new(
                json_err::codes::USAGE_ERROR,
                "not running in a phux pane and no `--pane` given",
                "run the mirror inside a pane, or pass `--pane @N`",
                EXIT_USAGE,
            )
            .emit(json)
        })
}

/// Connect, or report why not.
pub async fn dial(socket_path: &Path, json: bool) -> Result<Connection, ExitCode> {
    connect_socket(socket_path).await.map_err(|err| {
        json_err::Refusal::new(
            json_err::codes::NO_SERVER,
            err.to_string(),
            "start a server with `phux server --ensure`",
            EXIT_FAILURE,
        )
        .emit(json)
    })
}

/// This lane's one wire connection; a mirror redials through it too.
async fn connect_socket(
    socket_path: &std::path::Path,
) -> Result<Connection, phux_client::attach::AttachError> {
    Connection::connect(socket_path).await
}

/// Report a tree resource's failure and return the exit status.
pub fn report(json: bool, err: &TreeError) -> ExitCode {
    let (code, hint) = match err {
        TreeError::Unsupported(_) => (
            json_err::codes::SERVER_TOO_OLD,
            "update the phux server to one that serves this resource kind",
        ),
        TreeError::WrongKind { .. }
        | TreeError::ParentNotFound { .. }
        | TreeError::ParentKindMismatch { .. } => (
            json_err::codes::NO_SUCH_TARGET,
            "name a tree by its @N id; `open` names the pane the producer runs in",
        ),
        TreeError::Invalid(_) => (
            json_err::codes::RECORD_INVALID,
            "publish one document of the resource's kind or content type",
        ),
        TreeError::NotProducer(_) => (
            json_err::codes::WORKLOAD,
            "publish from the local owner connection",
        ),
        TreeError::NoProducer(_) => (
            json_err::codes::WORKLOAD,
            "keep `phux agent page mirror` running for the page",
        ),
        TreeError::Refused(_) => (json_err::codes::WORKLOAD, "see the message"),
        TreeError::Protocol(_) => (json_err::codes::TRANSPORT, "retry"),
    };
    json_err::Refusal::new(code, err.to_string(), hint, EXIT_FAILURE).emit(json)
}

/// Run a producer to an exit status. A setup failure or a refusal that the
/// producer already reported carries its own status.
fn run_command(command: impl std::future::Future<Output = Result<ExitCode, ExitCode>>) -> ExitCode {
    cli::cli_runtime()
        .and_then(|rt| rt.block_on(command))
        .unwrap_or_else(|code| code)
}
