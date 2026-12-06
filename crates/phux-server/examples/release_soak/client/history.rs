//! The history half of a soak client: page lineage, cursor bookkeeping and
//! history tombstones for the current generation.

use std::fmt::Write as _;

use bytes::Bytes;
use phux_protocol::BootstrapId;
use phux_protocol::wire::frame::{FrameKind, HistoryTombstoneReason};
use tokio::time::Instant;

use super::Conn;

/// A history walk from READY's cursor to FINISH, for the current generation.
#[derive(Debug, Default)]
pub(super) struct Walk {
    pub(super) pending: Option<(Bytes, Instant)>,
    /// Every cursor the server issued this generation (READY's and each
    /// page's `next_cursor`). The server may tombstone any of them on its
    /// own, e.g. `EXPIRED` for one left unused for 30 s.
    pub(super) issued: Vec<Bytes>,
    /// READY's cursor, held back while the walk is deferred.
    pub(super) deferred: Option<Bytes>,
    pub(super) next_page: u64,
    pub(super) rows: u64,
    pub(super) rejects: u32,
}

impl Conn<'_> {
    pub(super) async fn on_page(
        &mut self,
        page_seq: u64,
        cursor: &Bytes,
        next: Option<Bytes>,
        empty: bool,
        rows: u32,
    ) -> Result<(), String> {
        let (want, at) = self.walk.pending.take().ok_or("unsolicited HISTORY_PAGE")?;
        if *cursor != want {
            return Err("HISTORY_PAGE consumed another cursor".to_owned());
        }
        if page_seq != self.walk.next_page {
            return Err(format!(
                "history page lineage: expected {}, got {page_seq}",
                self.walk.next_page
            ));
        }
        if empty {
            return Err("empty native history page".to_owned());
        }
        let latency = at.elapsed().as_millis();
        self.walk.next_page += 1;
        self.walk.rows += u64::from(rows);
        self.walk.rejects = 0;
        let i = self.plan.index;
        self.fleet.update(i, |s| {
            s.history_pages += 1;
            s.max_page_ms = s.max_page_ms.max(latency);
        });
        if let Some(cursor) = next {
            self.walk.issued.push(cursor.clone());
            return self.request(cursor).await;
        }
        let total = self.walk.rows;
        self.fleet.walk_rows(total)?;
        self.walked = true;
        self.fleet.update(i, |s| {
            s.history_walks += 1;
            s.history_rows_min = if s.history_rows_min == 0 {
                total
            } else {
                s.history_rows_min.min(total)
            };
            s.history_rows_max = s.history_rows_max.max(total);
        });
        Ok(())
    }

    /// A tombstone ends one cursor, never the live generation. Accept it for
    /// a retired generation, the outstanding request, or any cursor the
    /// server issued this generation; anything else is a protocol fault.
    pub(super) fn on_history_tombstone(
        &mut self,
        stream_id: phux_protocol::StreamId,
        bootstrap_id: BootstrapId,
        cursor: &Bytes,
        reason: HistoryTombstoneReason,
    ) -> Result<(), String> {
        if self.retired.contains(&bootstrap_id) {
            return Ok(());
        }
        let current = self
            .generation
            .as_ref()
            .is_some_and(|g| g.is(stream_id, bootstrap_id));
        let pending = self.walk.pending.as_ref().is_some_and(|(c, _)| c == cursor);
        if current && (pending || self.walk.issued.contains(cursor)) {
            if pending {
                self.walk.pending = None;
            }
            let why = format!("{reason:?}");
            self.fleet.update(self.plan.index, |s| {
                s.history_tombstones += 1;
                match s
                    .history_tombstone_reasons
                    .iter_mut()
                    .find(|(r, _)| *r == why)
                {
                    Some((_, n)) => *n += 1,
                    None => s.history_tombstone_reasons.push((why, 1)),
                }
            });
            return Ok(());
        }
        Err(format!(
            "HISTORY_TOMBSTONE ({reason:?}) for cursor {} of {bootstrap_id:?}/{stream_id:?}, \
             which this connection never issued: current generation {:?}, retired {:?}, \
             pending {}, issued {} cursor(s) this generation",
            hex(cursor),
            self.generation
                .as_ref()
                .map(|g| (g.bootstrap_id, g.stream_id)),
            self.retired,
            self.walk
                .pending
                .as_ref()
                .map_or_else(|| "none".to_owned(), |(c, _)| hex(c)),
            self.walk.issued.len(),
        ))
    }

    pub(super) async fn request(&mut self, cursor: Bytes) -> Result<(), String> {
        self.send_request(cursor.clone(), 0, 0).await?;
        self.walk.pending = Some((cursor, Instant::now()));
        Ok(())
    }

    pub(super) async fn send_request(
        &mut self,
        cursor: Bytes,
        bytes: u32,
        rows: u32,
    ) -> Result<(), String> {
        let g = self
            .generation
            .as_ref()
            .ok_or("history request without a generation")?;
        let frame = FrameKind::HistoryRequest {
            terminal_id: g.terminal_id.clone(),
            stream_id: g.stream_id,
            bootstrap_id: g.bootstrap_id,
            cursor,
            max_bytes: bytes.max(1024 * 1024),
            // A native page keeps a whole cold page, which can exceed a
            // small row hint.
            max_rows: rows.max(4096),
        };
        self.link.send(&frame).await
    }
}

/// A cursor's first bytes in hex, with its length.
fn hex(cursor: &Bytes) -> String {
    let head = cursor.iter().take(12).fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    });
    format!("{head}..({} B)", cursor.len())
}
