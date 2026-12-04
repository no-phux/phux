//! What a producer needs from the CLI that runs it, inverted into a trait so
//! this crate never reaches into the `phux` binary: the CLI's error contract
//! and stdout, its runtime, the pane this process runs in, and target
//! resolution. The binary installs its implementation once, before any verb
//! runs, the way a logger is installed.

use std::fmt;
use std::future::Future;
use std::io::Write as _;
use std::path::Path;
use std::pin::Pin;
use std::process::ExitCode;
use std::sync::OnceLock;

use phux_protocol::ids::ResourceId;

use crate::json_err::Refusal;

/// A target resolution in flight; the CLI's resolver is not `Send`.
pub type Resolving<'a> = Pin<Box<dyn Future<Output = Result<ResourceId, ExitCode>> + 'a>>;

/// The CLI services a producer reports and resolves through.
pub trait Cli: Sync {
    /// Report `refusal` on the CLI's error channels (one JSON line under
    /// `json`) and return its exit status.
    fn refuse(&self, refusal: &Refusal, json: bool) -> ExitCode;
    /// Write one line to stdout; a reader hanging up ends the process cleanly.
    fn line(&self, args: fmt::Arguments<'_>);
    /// Write to stdout with no trailing newline.
    fn fragment(&self, args: fmt::Arguments<'_>);
    /// Print a human warning on stderr.
    fn warn(&self, args: fmt::Arguments<'_>);
    /// A current-thread runtime, or report why not and return the status.
    fn runtime(&self) -> Result<tokio::runtime::Runtime, ExitCode>;
    /// The pane this process runs in (`PHUX_TERMINAL_ID`), if any.
    fn own_terminal_id(&self) -> Option<u32>;
    /// Resolve `target` to a resource on the server at `socket`, or report
    /// why not.
    fn resolve<'a>(
        &'a self,
        socket: &'a Path,
        target: &'a str,
        verb: &'a str,
        json: bool,
    ) -> Resolving<'a>;
}

static INSTALLED: OnceLock<&'static dyn Cli> = OnceLock::new();

/// Install the CLI every producer reports through; the first install wins.
pub fn install(cli: &'static dyn Cli) {
    let _ = INSTALLED.set(cli);
}

/// The installed CLI, or a plain one where none was installed (unit tests).
fn get() -> &'static dyn Cli {
    INSTALLED.get().copied().unwrap_or(&Plain)
}

pub(crate) fn refuse(refusal: &Refusal, json: bool) -> ExitCode {
    get().refuse(refusal, json)
}

pub(crate) fn line(args: fmt::Arguments<'_>) {
    get().line(args);
}

pub(crate) fn fragment(args: fmt::Arguments<'_>) {
    get().fragment(args);
}

pub(crate) fn warn(args: fmt::Arguments<'_>) {
    get().warn(args);
}

pub(crate) fn cli_runtime() -> Result<tokio::runtime::Runtime, ExitCode> {
    get().runtime()
}

pub(crate) fn own_terminal_id() -> Option<u32> {
    get().own_terminal_id()
}

pub(crate) fn resolve<'a>(
    socket: &'a Path,
    target: &'a str,
    verb: &'a str,
    json: bool,
) -> Resolving<'a> {
    get().resolve(socket, target, verb, json)
}

/// Unstyled reporting with no pane and no resolver, for a producer run
/// without the `phux` binary.
struct Plain;

impl Cli for Plain {
    fn refuse(&self, refusal: &Refusal, _json: bool) -> ExitCode {
        eprintln!("{}", refusal.message);
        ExitCode::from(refusal.exit)
    }

    fn line(&self, args: fmt::Arguments<'_>) {
        let _ = writeln!(std::io::stdout().lock(), "{args}");
    }

    fn fragment(&self, args: fmt::Arguments<'_>) {
        let _ = write!(std::io::stdout().lock(), "{args}");
    }

    fn warn(&self, args: fmt::Arguments<'_>) {
        eprintln!("{args}");
    }

    fn runtime(&self) -> Result<tokio::runtime::Runtime, ExitCode> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| ExitCode::FAILURE)
    }

    fn own_terminal_id(&self) -> Option<u32> {
        None
    }

    fn resolve<'a>(
        &'a self,
        _socket: &'a Path,
        target: &'a str,
        _verb: &'a str,
        json: bool,
    ) -> Resolving<'a> {
        Box::pin(async move {
            Err(Refusal::new(
                crate::json_err::codes::NO_SUCH_TARGET,
                format!("cannot resolve {target} without the phux CLI"),
                "run the producer through `phux`",
                crate::exit_codes::EXIT_FAILURE,
            )
            .emit(json))
        })
    }
}
