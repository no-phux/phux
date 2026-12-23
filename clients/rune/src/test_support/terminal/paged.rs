//! A terminal whose older history arrives a page at a time, each page only
//! when the test sends it, as a server's does over a real connection.

use bytes::Bytes;
use libghostty_vt::Terminal;
use phux_protocol::caps::{
    BootstrapProfile, BootstrapStreamProfile, EngineCodec, EngineFeatureSet,
};
use phux_protocol::ids::{BootstrapId, StreamId};
use phux_protocol::wire::frame::FrameKind;
use phux_vt::snapshot::{EncodedSnapshot, SnapshotCaptureLimits};
use phux_wire_fixtures::{BootstrapOptions, bootstrap_frames_with};

use super::{Client, PredictionStyle, Replica, ResourceId, ServerCapabilities, Shape, decoded};

const CODEC: EngineCodec = EngineCodec::LibghosttySnapshotV1;
const CURSOR: &[u8] = b"older";

pub(super) const fn profile() -> BootstrapProfile {
    BootstrapProfile::NativeState {
        codec: CODEC,
        features: EngineFeatureSet::required_native(),
    }
}

/// A terminal's checkpoint: its screen, then its history, newest page first.
pub(crate) struct Checkpoint {
    screen: Bytes,
    /// Each page, its rows, and whether it is the last.
    history: Vec<(Bytes, u32, bool)>,
}

impl Checkpoint {
    fn of(cols: u16, rows: u16, text: &str) -> Self {
        let mut terminal = Terminal::new(cols, rows).expect("a terminal");
        terminal
            .set_scrollback_max_bytes(Some(usize::MAX))
            .expect("scrollback");
        terminal
            .set_continuation_max_bytes(64 * 1024)
            .expect("continuation");
        terminal.vt_write(text.as_bytes());
        let limits = SnapshotCaptureLimits {
            max_bytes: 64 * 1024 * 1024,
            max_record_bytes: 64 * 1024,
            max_records: 10_000,
            max_rows: 10_000,
        };
        let capture = EncodedSnapshot::capture(&mut terminal, limits).expect("a capture");
        let ready = capture.prefix_records.last().expect("a prefix").end;
        Self {
            screen: capture.bytes.slice(..ready),
            history: capture
                .history
                .iter()
                .map(|unit| {
                    let rows = u32::try_from(unit.rows).expect("a page's rows");
                    (capture.bytes.slice(unit.range.clone()), rows, unit.finish)
                })
                .collect(),
        }
    }

    pub(super) fn bootstrap(
        &self,
        client: &Client,
        id: &ResourceId,
        ids: [u64; 2],
        size: (u16, u16),
    ) {
        let options = BootstrapOptions {
            profile: BootstrapStreamProfile::NativeState { codec: CODEC },
            base_seq: 0,
            history_cursor: Some(CURSOR.to_vec()),
        };
        for frame in bootstrap_frames_with(id, ids, size.into(), &self.screen, options) {
            client.feed(frame).expect("bootstrap");
        }
    }
}

impl Replica {
    /// One terminal that has printed `text`, with none of its history here
    /// yet: [`Self::older`] sends that.
    pub(crate) fn paged(cols: u16, rows: u16, text: &str) -> Self {
        Self::with_shape_and_style(
            Shape {
                size: (cols, rows),
                terminals: 1,
                sessions: 1,
                streamed: 1,
                capabilities: ServerCapabilities::new(),
                home_only: false,
                // Lives as long as the test, and keeps `Shape` `Copy`.
                checkpoint: Some(Box::leak(Box::new(Checkpoint::of(cols, rows, text)))),
            },
            PredictionStyle::Underline,
        )
    }

    /// Send page `page` of the history, counted from 0 at the newest: how
    /// many rows it had, or `None` past the last.
    pub(crate) fn older(&self, page: usize) -> Option<u32> {
        let (payload, rows, last) = self.shape.checkpoint?.history.get(page)?;
        self.client
            .feed(FrameKind::HistoryPage {
                terminal_id: self.terminal.clone(),
                stream_id: StreamId::new(1).expect("nonzero"),
                bootstrap_id: BootstrapId::new(1).expect("nonzero"),
                page_seq: page as u64 + 1,
                cursor: Bytes::from_static(CURSOR),
                next_cursor: (!last).then(|| Bytes::from_static(CURSOR)),
                payload: payload.clone(),
                rows: *rows,
            })
            .expect("a history page");
        Some(*rows)
    }

    /// Whether the window has asked for older history since the last look.
    pub(crate) fn wants_older(&self) -> bool {
        decoded(&self.client)
            .iter()
            .any(|frame| matches!(frame, FrameKind::HistoryRequest { .. }))
    }
}
