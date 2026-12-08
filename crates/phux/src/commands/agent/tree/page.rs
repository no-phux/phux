//! `phux agent page mirror|navigate|click|type|key|scroll|paste|copy`: a
//! browser page as a tree and a surface, and input for it.

use std::path::PathBuf;
use std::process::ExitCode;

use phux_client::tree::{self, DocumentInput, DocumentKey};

use super::surface::{FrameFormat, FrameOpts};
use super::{SCHEMA_VERSION, run_on_target};
use crate::commands::json_err;
use crate::exit_codes::EXIT_USAGE;

/// `phux agent page mirror`: drive a browser page over the Chrome debugging protocol (CDP).
#[derive(Debug, usage::Subcommands)]
pub(crate) enum PageAction {
    /// Mirror a browser page into a tree and a surface until Ctrl-C
    Mirror {
        /// A fragment of the page's title or URL, or `first`.
        page: String,
        /// The browser's debugging port (default 9222).
        #[usage(long, value_name = "PORT")]
        port: Option<u16>,
        /// The pane the documents bind to; this process's own pane when absent.
        #[usage(long, value_name = "PANE")]
        pane: Option<String>,
        /// How long between accessibility-tree reads (default 1s). A bare
        /// number is milliseconds.
        #[usage(long, value_name = "DURATION")]
        interval: Option<crate::commands::duration::DurationArg<crate::commands::duration::Millis>>,
        /// Exit once this process is gone, as the app that launched the mirror passes its own.
        #[usage(long, value_name = "PID")]
        parent_pid: Option<u32>,
        #[usage(flatten)]
        frames: FrameOpts,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Load a URL in a mirrored page
    Navigate {
        /// The page's surface or tree.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// The URL to load.
        url: String,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Click a mirrored page at a point of its surface image, in image pixels
    Click {
        /// The page's surface or tree.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// Pixels from the image's left edge.
        #[usage(value_name = "X")]
        x: u32,
        /// Pixels from the image's top edge.
        #[usage(value_name = "Y")]
        y: u32,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Drag across a mirrored page or screen with the left button
    ///
    /// Drags from one point of its surface image to another, which selects
    /// text.
    Drag {
        /// The document's surface or tree.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// Where the press lands: pixels from the image's left edge.
        #[usage(value_name = "X1")]
        x1: u32,
        /// Where the press lands: pixels from the image's top edge.
        #[usage(value_name = "Y1")]
        y1: u32,
        /// Where the release lands: pixels from the image's left edge.
        #[usage(value_name = "X2")]
        x2: u32,
        /// Where the release lands: pixels from the image's top edge.
        #[usage(value_name = "Y2")]
        y2: u32,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Type text into a mirrored page's focused field
    Type {
        /// The page's surface or tree.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// The text to insert.
        text: String,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Press one key in a mirrored page: Enter, Tab, Backspace, Escape, or an arrow
    Key {
        /// The page's surface or tree.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// The key, e.g. `Enter` or `ArrowDown`.
        key: String,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Scroll a mirrored page or screen by a delta in surface image pixels
    Scroll {
        /// The document's surface or tree.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// Horizontal pixels; positive scrolls right.
        #[usage(value_name = "DX", allow_negative_numbers)]
        dx: i32,
        /// Vertical pixels; positive scrolls down.
        #[usage(value_name = "DY", allow_negative_numbers)]
        dy: i32,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Paste text into a mirrored page or screen
    ///
    /// A window or display puts the text on the host clipboard and presses
    /// the paste chord.
    Paste {
        /// The document's surface or tree.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// The text to paste.
        text: String,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Print the host clipboard's text, read by a mirrored page's or screen's producer
    Copy {
        /// The document's surface or tree.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
}

pub(crate) fn run_page(action: &PageAction, socket: Option<PathBuf>) -> ExitCode {
    match action {
        PageAction::Mirror {
            page,
            port,
            pane,
            interval,
            parent_pid,
            frames,
            json,
        } => {
            phux_producer::exit_with(*parent_pid);
            match frames.resolve(*json, FrameFormat::Jpeg) {
                Ok(frames) => phux_producer::page::run_mirror(phux_producer::page::MirrorArgs {
                    page,
                    port: port.unwrap_or(9222),
                    pane: pane.as_deref(),
                    interval_ms: interval
                        .map_or(1000, crate::commands::duration::DurationArg::millis),
                    frames,
                    json: *json,
                    socket,
                }),
                Err(code) => code,
            }
        }
        PageAction::Navigate { target, url, json } => run_send(
            target,
            DocumentInput::Navigate { url: url.clone() },
            *json,
            socket,
        ),
        PageAction::Click { target, x, y, json } => {
            run_send(target, DocumentInput::Click { x: *x, y: *y }, *json, socket)
        }
        PageAction::Drag {
            target,
            x1,
            y1,
            x2,
            y2,
            json,
        } => run_send(
            target,
            DocumentInput::Drag {
                from: (*x1, *y1),
                to: (*x2, *y2),
            },
            *json,
            socket,
        ),
        PageAction::Type { target, text, json } => run_send(
            target,
            DocumentInput::Type { text: text.clone() },
            *json,
            socket,
        ),
        PageAction::Key { target, key, json } => match parse_key(key, *json) {
            Ok(key) => run_send(target, DocumentInput::Key { key }, *json, socket),
            Err(code) => code,
        },
        PageAction::Scroll {
            target,
            dx,
            dy,
            json,
        } => run_send(
            target,
            DocumentInput::Scroll { dx: *dx, dy: *dy },
            *json,
            socket,
        ),
        PageAction::Paste { target, text, json } => run_send(
            target,
            DocumentInput::Paste {
                text: text.clone(),
                chord: true,
            },
            *json,
            socket,
        ),
        PageAction::Copy { target, json } => run_copy(target, *json, socket),
    }
}

/// The key `name` names, or a usage error listing the keys.
fn parse_key(name: &str, json: bool) -> Result<DocumentKey, ExitCode> {
    DocumentKey::parse(name).ok_or_else(|| {
        let keys: Vec<&str> = DocumentKey::ALL.iter().map(|key| key.name()).collect();
        json_err::Refusal::new(
            json_err::codes::USAGE_ERROR,
            format!("unknown key {name}", name = crate::output::quoted(name)),
            format!("name one of {}", keys.join(", ")),
            EXIT_USAGE,
        )
        .emit(json)
    })
}

/// Send `input` to the producer of the page `target` names.
fn run_send(target: &str, input: DocumentInput, json: bool, socket: Option<PathBuf>) -> ExitCode {
    let verb = "agent page input";
    run_on_target(target, verb, json, socket, async move |conn, resource| {
        tree::send_input(conn, resource, input).await?;
        if json {
            outln!(
                "{}",
                serde_json::json!({
                    "schema_version": SCHEMA_VERSION,
                    "sent": phux_client::selector::format_terminal_id(resource),
                })
            );
        }
        Ok(ExitCode::SUCCESS)
    })
}

/// Print the host clipboard's text from the producer of the page `target`
/// names.
fn run_copy(target: &str, json: bool, socket: Option<PathBuf>) -> ExitCode {
    let verb = "agent page copy";
    run_on_target(target, verb, json, socket, async |conn, resource| {
        let text = tree::copy_clipboard(conn, resource).await?;
        if json {
            outln!(
                "{}",
                serde_json::json!({ "schema_version": SCHEMA_VERSION, "text": text })
            );
        } else {
            outln!("{text}");
        }
        Ok(ExitCode::SUCCESS)
    })
}
