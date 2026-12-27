use std::path::PathBuf;
use std::process::ExitCode;

use base64::Engine as _;
use phux_client::snapshot::ScreenState;

mod text;

use text::{clip_viewport, print_screen_box, print_screen_rows, trim_below_cursor};

use crate::commands::SnapshotFormat;

/// Options for the structured pane read.
pub(crate) struct ReadOpts {
    /// History window: `None` viewport only, `Some(0)` all retained
    /// history, `Some(n)` the most-recent `n` rows (`phux-o1v`).
    pub scrollback: Option<u32>,
    /// Request the sparse per-cell semantic/style projection (`phux-8yl`).
    pub cells: bool,
    /// Row-count window over the rendered rows: `None` off, `Some(0)` all,
    /// `Some(n)` the most recent `n`.
    pub tail: Option<u32>,
    /// Join soft-wrapped rows into logical lines.
    pub unwrap: bool,
    /// Drop the blank rows below the cursor.
    pub to_cursor: crate::commands::ToCursorOpt,
    /// Only what the pane printed after its current agent registered.
    pub since_agent: bool,
    /// Render through the server's libghostty-vt Formatter instead of the
    /// lines/cells JSON (`--format html|vt`, D9).
    pub format: Option<SnapshotFormat>,
    /// Where a document resource's content goes (`--out`); refused for a
    /// Terminal.
    pub out: Option<PathBuf>,
}

/// The history to ask the server for, and how it is to render the screen as
/// well: through libghostty's Formatter, `--unwrap` on the byte's high bit.
pub(crate) fn asked(read: &ReadOpts) -> (Option<u32>, u8) {
    // Since the agent started means all of it unless a window bounds it.
    let history = history_request(read).or_else(|| read.since_agent.then_some(0));
    let mut format = rendered_format(read).map_or(0, |format| {
        let unwrap = if read.unwrap {
            phux_client::snapshot::SCREEN_FORMAT_UNWRAP
        } else {
            0
        };
        format.wire_byte() | unwrap
    });
    if read.since_agent {
        format |= phux_protocol::wire::frame::GET_SCREEN_SINCE_AGENT;
    }
    (history, format)
}

/// Print a screen as it was asked for.
pub(crate) fn show(screen: ScreenState, read: &ReadOpts, json: bool) -> ExitCode {
    // Before unwrapping: the cursor's row indexes the grid.
    let screen = if read.to_cursor.to_cursor {
        trim_below_cursor(screen)
    } else {
        screen
    };
    // ADR-0077's client-side projections, shared with MCP `phux_snapshot`.
    let screen = phux_client::snapshot::project(screen, read.unwrap, read.tail);

    if json {
        crate::output::json(&screen)
    } else if rendered_format(read).is_some() {
        print_rendered_capture(&screen)
    } else {
        let screen = clip_viewport(screen, read.tail);
        let terminal = std::io::IsTerminal::is_terminal(&std::io::stdout());
        if terminal && !read.unwrap {
            print_screen_box(&screen);
        } else {
            print_screen_rows(&screen, terminal);
        }
        ExitCode::SUCCESS
    }
}

/// The server-side rendering asked for; `--format text` is the plain read.
fn rendered_format(read: &ReadOpts) -> Option<SnapshotFormat> {
    read.format.filter(|format| *format != SnapshotFormat::Text)
}

/// The flags that read a screen, and whether each was given.
pub(crate) fn screen_flags(read: &ReadOpts) -> [(&'static str, bool); 7] {
    [
        ("--scrollback", read.scrollback.is_some()),
        ("--cells", read.cells),
        ("--tail", read.tail.is_some()),
        ("--unwrap", read.unwrap),
        ("--to-cursor", read.to_cursor.to_cursor),
        ("--format", rendered_format(read).is_some()),
        ("--since-agent", read.since_agent),
    ]
}

/// `--format html|vt`: write the rendered capture straight to stdout (no
/// newline added). `--json` emits the whole `ScreenState` instead.
fn print_rendered_capture(screen: &ScreenState) -> ExitCode {
    let Some(rendered) = screen.rendered.as_ref() else {
        error!("snapshot: server returned no rendered capture");
        return ExitCode::FAILURE;
    };
    if rendered.format == phux_client::snapshot::RENDERED_FORMAT_VT {
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(&rendered.data) else {
            error!("snapshot: malformed base64 in rendered VT capture");
            return ExitCode::FAILURE;
        };
        crate::output::bytes(&bytes);
    } else {
        crate::output::bytes(rendered.data.as_bytes());
    }
    ExitCode::SUCCESS
}

/// The history window to ask the server for
/// ([`phux_client::snapshot::history_request`]).
const fn history_request(read: &ReadOpts) -> Option<u32> {
    phux_client::snapshot::history_request(read.scrollback, read.tail)
}

impl From<crate::commands::SnapshotArgs> for ReadOpts {
    fn from(args: crate::commands::SnapshotArgs) -> Self {
        Self {
            scrollback: args.scrollback,
            cells: args.cells,
            tail: args.tail,
            unwrap: args.unwrap,
            to_cursor: args.to_cursor,
            since_agent: args.since.since_agent,
            format: args.format,
            out: args.out,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The CLI flags reach the library's history rule unchanged: `--tail N`
    /// asks for `N` history rows, and an explicit `--scrollback` wins. The
    /// projection itself is pinned beside its one implementation in
    /// `phux_client::snapshot`.
    #[test]
    fn history_request_prefers_an_explicit_scrollback() {
        let opts = |scrollback, tail| ReadOpts {
            scrollback,
            cells: false,
            tail,
            unwrap: false,
            to_cursor: crate::commands::ToCursorOpt { to_cursor: false },
            since_agent: false,
            format: None,
            out: None,
        };
        assert_eq!(history_request(&opts(None, None)), None);
        assert_eq!(history_request(&opts(None, Some(80))), Some(80));
        assert_eq!(history_request(&opts(Some(5), Some(80))), Some(5));
    }

    /// `--out` names where a document's content goes; a whole session
    /// has none, so the two are refused together at the parser.
    #[test]
    fn out_parses_and_conflicts_with_rendered() {
        let parsed = crate::parse_cli(["phux", "snapshot", "--out", "frame.png", "@3"])
            .ok()
            .and_then(|cli| cli.command);
        let Some(crate::commands::Command::Snapshot(args)) = parsed else {
            panic!("expected the snapshot variant");
        };
        assert_eq!(args.out.as_deref(), Some(std::path::Path::new("frame.png")));
        assert!(crate::parse_cli(["phux", "snapshot", "--out", "f", "--rendered"]).is_err());
    }
}
