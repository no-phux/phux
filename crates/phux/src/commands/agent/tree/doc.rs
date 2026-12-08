//! `phux agent doc open|publish|snapshot|follow`: the verbs over a typed
//! `Document`, whose documents are of the content type it was opened with.
//! `serve` is the producer contract any language speaks over a pipe;
//! `folder` and `notifications` are producers built on it
//! (`docs/resource-kinds.md#publish-your-own-kind`).

use std::path::PathBuf;
use std::process::ExitCode;

use phux_client::tree::{self, Kind};

use super::{SCHEMA_VERSION, Sink, run_follow, run_on_target, run_publish, run_snapshot};

/// `phux agent doc open|publish|snapshot|follow`.
#[derive(Debug, usage::Subcommands)]
pub(crate) enum DocAction {
    /// Open a document under the pane its producer runs in
    Open {
        /// The parent pane.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// The content type, a MIME type such as `text/markdown`.
        #[usage(long = "type", value_name = "MIME")]
        content_type: String,
        /// A name for the document.
        #[usage(long, value_name = "NAME")]
        name: Option<String>,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Replace the document from a file, or stdin
    Publish {
        /// The document resource.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// The document; stdin when absent.
        #[usage(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Write the newest document to a file, or stdout
    ///
    /// Text goes out with control characters shown as signs; a binary
    /// document goes only into a pipe.
    Snapshot {
        /// The document resource.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// Where the document goes; stdout when absent.
        #[usage(long, value_name = "PATH")]
        out: Option<PathBuf>,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Produce a document over a pipe until stdin ends
    ///
    /// Each stdin line `{"text": ...}` or `{"base64": ...}` replaces the
    /// document; stdout prints an `opened` line, then one `input` line per
    /// viewer intent.
    Serve {
        /// The content type, a MIME type such as `text/markdown`.
        #[usage(long = "type", value_name = "MIME")]
        content_type: String,
        /// A name for the document.
        #[usage(long, value_name = "NAME")]
        name: Option<String>,
        /// The parent pane; this process's own pane when absent.
        #[usage(long, value_name = "PANE")]
        pane: Option<String>,
    },
    /// Keep a directory listed as a Markdown document, refreshed on change
    ///
    /// A `navigate` intent opens a subdirectory.
    Folder {
        /// The directory.
        path: PathBuf,
        /// A name for the document; the directory's name when absent.
        #[usage(long, value_name = "NAME")]
        name: Option<String>,
        /// The parent pane; this process's own pane when absent.
        #[usage(long, value_name = "PANE")]
        pane: Option<String>,
        /// How long between rereads (default 2s). A bare number is seconds.
        #[usage(long, value_name = "DURATION")]
        interval: Option<crate::commands::duration::DurationArg>,
    },
    /// Keep this host's desktop notifications as a Markdown document
    ///
    /// Linux only: reads freedesktop Notifications on the session bus.
    Notifications {
        /// A name for the document (default `notifications`).
        #[usage(long, value_name = "NAME")]
        name: Option<String>,
        /// The parent pane; this process's own pane when absent.
        #[usage(long, value_name = "PANE")]
        pane: Option<String>,
        /// How many to keep, newest first (default 50).
        #[usage(long, value_name = "N")]
        keep: Option<usize>,
    },
    /// Write every document as it arrives
    Follow {
        /// The document resource.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// Where each document goes, replacing the file; stdout when absent.
        #[usage(long, value_name = "PATH")]
        out: Option<PathBuf>,
        /// Give up after this long. A bare number is seconds.
        #[usage(long, value_name = "DURATION")]
        timeout: Option<crate::commands::duration::DurationArg>,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
}

pub(crate) fn run_doc(action: &DocAction, socket: Option<PathBuf>) -> ExitCode {
    match action {
        DocAction::Open {
            target,
            content_type,
            name,
            json,
        } => run_open(target, content_type, name.as_deref(), *json, socket),
        DocAction::Publish { target, file, json } => {
            run_publish(Kind::Document, target, file.as_deref(), *json, socket)
        }
        DocAction::Snapshot { target, out, json } => {
            run_snapshot(Kind::Document, target, out.as_deref(), *json, socket)
        }
        DocAction::Serve {
            content_type,
            name,
            pane,
        } => phux_producer::doc::serve(content_type, name.as_deref(), pane.as_deref(), socket),
        DocAction::Folder {
            path,
            name,
            pane,
            interval,
        } => phux_producer::doc::folder(
            path,
            name.as_deref(),
            pane.as_deref(),
            interval.map(crate::commands::duration::DurationArg::secs_ceil),
            socket,
        ),
        DocAction::Notifications { name, pane, keep } => {
            phux_producer::doc::notifications(name.as_deref(), pane.as_deref(), *keep, socket)
        }
        DocAction::Follow {
            target,
            out,
            timeout,
            json,
        } => run_follow(
            Kind::Document,
            target,
            Sink {
                until: None,
                out: out.as_deref(),
            },
            timeout.map(crate::commands::duration::DurationArg::secs_ceil),
            *json,
            socket,
        ),
    }
}

fn run_open(
    target: &str,
    content_type: &str,
    name: Option<&str>,
    json: bool,
    socket: Option<PathBuf>,
) -> ExitCode {
    let verb = "agent doc open";
    run_on_target(target, verb, json, socket, async |conn, parent| {
        let opened = tree::open_document(conn, parent, content_type, name).await?;
        let resource = phux_client::selector::format_terminal_id(&opened.resource);
        if json {
            outln!(
                "{}",
                serde_json::json!({
                    "schema_version": SCHEMA_VERSION,
                    "resource": resource,
                    "parent": phux_client::selector::format_terminal_id(&opened.parent),
                    "content_type": content_type,
                    "name": name,
                })
            );
        } else {
            outln!("{resource}");
        }
        Ok(ExitCode::SUCCESS)
    })
}
