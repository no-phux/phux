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

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use phux_client::attach::connection::Connection;
use phux_client::tree::{self, Document, FollowEnd, Kind, TreeError, image_size};
use phux_config::socket::default_socket_path;
use phux_producer::{SCHEMA_VERSION, dial, tree as mirror};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::ControlClass;

use super::run_command;
use crate::commands::{json_err, parse_selector, resolve_target};
use crate::exit_codes::{EXIT_FAILURE, EXIT_USAGE};

mod app_run;
pub(crate) mod click;
mod doc;
mod page;
mod print;
mod surface;
mod surface_standing;

pub(crate) use app_run::{AppAction, DisplayAction, run_app, run_display};
pub(crate) use doc::{DocAction, run_doc};
#[cfg(feature = "line2")]
pub(crate) use page::parse_key;
pub(crate) use page::{PageAction, run_page};
pub(crate) use phux_producer::report;
pub(crate) use print::print_document;
pub(crate) use surface::SurfaceAction;
pub(crate) use surface::run_surface;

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

pub(super) fn run_tree(action: &TreeAction, socket: Option<PathBuf>) -> ExitCode {
    match action {
        TreeAction::Open { target, app, json } => {
            run_open(Kind::Tree, target, app, None, *json, socket)
        }
        TreeAction::Publish { target, file, json } => {
            run_publish(Kind::Tree, target, file.as_deref(), *json, socket)
        }
        TreeAction::Snapshot { target, json } => {
            run_snapshot(Kind::Tree, target, None, *json, socket)
        }
        TreeAction::Mirror {
            app,
            pid,
            pane,
            interval,
            depth,
            parent_pid,
            json,
        } => {
            phux_producer::exit_with(*parent_pid);
            mirror::run_mirror(mirror::MirrorArgs {
                app,
                pid: *pid,
                pane: pane.as_deref(),
                interval_ms: interval.map_or(500, crate::commands::duration::DurationArg::millis),
                depth: depth.unwrap_or(24),
                json: *json,
                socket,
            })
        }
        TreeAction::Click { args } => click::run_click(args, socket),
        TreeAction::Follow {
            target,
            until,
            timeout,
            json,
        } => run_follow(
            Kind::Tree,
            target,
            Sink {
                until: until.as_deref(),
                out: None,
            },
            timeout.map(crate::commands::duration::DurationArg::secs_ceil),
            *json,
            socket,
        ),
    }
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

/// Resolve `target` and connect, or report why not.
fn run_on_target(
    target: &str,
    verb: &str,
    json: bool,
    socket: Option<PathBuf>,
    action: impl AsyncFnOnce(&mut Connection, &ResourceId) -> Result<ExitCode, TreeError>,
) -> ExitCode {
    run_command(async {
        let socket = socket.unwrap_or_else(default_socket_path);
        let resource = resolve(&socket, target, verb, json).await?;
        let mut conn = dial(&socket, json).await?;
        action(&mut conn, &resource)
            .await
            .map_err(|err| report(json, &err))
    })
}

/// Where a followed document goes, and what ends the follow.
#[derive(Clone, Copy)]
pub(super) struct Sink<'a> {
    /// Stop as soon as a document contains this text (trees).
    pub(super) until: Option<&'a str>,
    /// Write each document to this file instead of stdout (surfaces).
    pub(super) out: Option<&'a std::path::Path>,
}

fn run_open(
    kind: Kind,
    target: &str,
    app: &str,
    control: Option<ControlClass>,
    json: bool,
    socket: Option<PathBuf>,
) -> ExitCode {
    if app.trim().is_empty() {
        return json_err::Refusal::new(
            json_err::codes::RECORD_INVALID,
            format!("what the {} mirrors must be named", kind.label()),
            "e.g. `--app Safari` for a tree, `--window Safari` for a surface",
            EXIT_USAGE,
        )
        .emit(json);
    }
    let verb = "agent tree open";
    run_on_target(target, verb, json, socket, async |conn, parent| {
        let opened = tree::open_kind(conn, kind, parent, app, control).await?;
        let resource = crate::commands::attach::far::address(&opened.resource);
        if json {
            outln!(
                "{}",
                serde_json::json!({
                    "schema_version": SCHEMA_VERSION,
                    "resource": resource,
                    "parent": crate::commands::attach::far::address(&opened.parent),
                    "app": app,
                    "control": control.map(ControlClass::name),
                })
            );
        } else {
            outln!("{resource}");
        }
        Ok(ExitCode::SUCCESS)
    })
}

pub(super) fn run_publish(
    kind: Kind,
    target: &str,
    file: Option<&std::path::Path>,
    json: bool,
    socket: Option<PathBuf>,
) -> ExitCode {
    let mut bytes = Vec::new();
    let read = match file {
        Some(path) => std::fs::read(path).map(|content| bytes = content),
        None => std::io::stdin().read_to_end(&mut bytes).map(|_| ()),
    };
    if let Err(err) = read {
        return json_err::Refusal::new(
            json_err::codes::USAGE_ERROR,
            format!("could not read the document: {err}"),
            "pass `--file PATH` or pipe the document to stdin",
            EXIT_USAGE,
        )
        .emit(json);
    }
    let shape = match kind {
        Kind::Tree => serde_json::from_slice::<serde_json::Value>(&bytes)
            .map(|_| ())
            .map_err(|err| format!("the document is not JSON: {err}")),
        Kind::Surface => image_size(&bytes).map(|_| ()),
        // The server checks a typed document against its content type.
        Kind::Document => Ok(()),
    };
    if let Err(message) = shape {
        return json_err::Refusal::new(
            json_err::codes::RECORD_INVALID,
            message,
            "publish one JSON document to a tree, one PNG or JPEG image to a surface",
            EXIT_USAGE,
        )
        .emit(json);
    }
    let verb = "agent tree publish";
    run_on_target(target, verb, json, socket, async move |conn, resource| {
        let published = tree::publish(conn, resource, bytes).await?;
        if json {
            outln!(
                "{}",
                serde_json::json!({
                    "schema_version": SCHEMA_VERSION,
                    "seq": published.seq,
                    "ts_ms": published.ts_ms,
                })
            );
        }
        Ok(ExitCode::SUCCESS)
    })
}

pub(super) fn run_snapshot(
    kind: Kind,
    target: &str,
    out: Option<&Path>,
    json: bool,
    socket: Option<PathBuf>,
) -> ExitCode {
    let verb = "agent tree snapshot";
    run_on_target(target, verb, json, socket, async |conn, resource| {
        let document = tree::snapshot(conn, resource).await?;
        Ok(print_document(kind, json, out, &document))
    })
}

pub(super) fn run_follow(
    kind: Kind,
    target: &str,
    sink: Sink<'_>,
    timeout: Option<u64>,
    json: bool,
    socket: Option<PathBuf>,
) -> ExitCode {
    let Sink { until, out } = sink;
    let verb = "agent tree follow";
    run_on_target(target, verb, json, socket, async |conn, resource| {
        let follow = tree::follow(conn, resource, |document: Document| {
            let hit =
                until.is_some_and(|text| String::from_utf8_lossy(&document.bytes).contains(text));
            if until.is_none() || hit {
                // A follow keeps going past one undeliverable document, as before.
                let _ = print_document(kind, json, out, &document);
            }
            !hit
        });
        let end = if let Some(secs) = timeout {
            match tokio::time::timeout(Duration::from_secs(secs), follow).await {
                Ok(outcome) => outcome?,
                Err(_) => {
                    return Ok(json_err::Refusal::new(
                        json_err::codes::WORKLOAD,
                        format!("no document matched within {secs}s"),
                        "raise `--timeout` or loosen `--until`",
                        EXIT_FAILURE,
                    )
                    .emit(json));
                }
            }
        } else {
            follow.await?
        };
        if end == FollowEnd::Stopped || until.is_none() {
            return Ok(ExitCode::SUCCESS);
        }
        Ok(json_err::Refusal::new(
            json_err::codes::WORKLOAD,
            format!(
                "the tree {} before a document matched",
                if end == FollowEnd::Closed {
                    "closed"
                } else {
                    "disconnected"
                }
            ),
            "the producer closed or the connection dropped",
            EXIT_FAILURE,
        )
        .emit(json))
    })
}
