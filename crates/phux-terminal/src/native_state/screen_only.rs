//! What a pane is captured as when its own state cannot be: its screen.

use phux_protocol::caps::ImageProtocolSet;

use super::{
    CONTINUATION_LIMIT, EncodedSnapshot, GhosttyTerminal, SnapshotCaptureLimits,
    SnapshotHistoryRecord,
};
use crate::grid::SnapshotSynthesizer;

/// The screen of `terminal`, painted on a stand-in that has no history.
///
/// One pane must not keep a person out of a whole session, so this is tried
/// before a capture is given up. Its only history record fits no page: whoever
/// asks for it learns that the history ends there and not that it is empty.
pub(super) fn capture(
    terminal: &GhosttyTerminal<'static>,
    limits: SnapshotCaptureLimits,
) -> Option<EncodedSnapshot> {
    // The pictures may be what does not fit.
    [ImageProtocolSet::all(), ImageProtocolSet::new()]
        .into_iter()
        .find_map(|images| painted(terminal, limits, images).ok())
}

fn painted(
    terminal: &GhosttyTerminal<'static>,
    limits: SnapshotCaptureLimits,
    images: ImageProtocolSet,
) -> Result<EncodedSnapshot, Box<dyn std::error::Error>> {
    let screen = SnapshotSynthesizer::synthesize_bounded(terminal, limits.max_bytes, images)?;
    let (cols, rows) = (screen.cols, screen.rows);
    let mut stand_in = GhosttyTerminal::new(cols, rows)?;
    stand_in.resize(
        cols,
        rows,
        terminal.width_px()? / u32::from(cols.max(1)),
        terminal.height_px()? / u32::from(rows.max(1)),
    )?;
    stand_in.set_continuation_max_bytes(CONTINUATION_LIMIT)?;
    phux_vt::kitty_replay::configure_terminal_for_kitty_graphics(&mut stand_in)?;
    stand_in.set_default_fg_color(terminal.fg_color()?)?;
    stand_in.set_default_bg_color(terminal.bg_color()?)?;
    stand_in.vt_write(&screen.bytes);
    let mut snapshot = EncodedSnapshot::capture(&mut stand_in, limits)?;
    snapshot.history = vec![SnapshotHistoryRecord {
        range: 0..0,
        rows: usize::MAX,
        finish: false,
    }];
    Ok(snapshot)
}
