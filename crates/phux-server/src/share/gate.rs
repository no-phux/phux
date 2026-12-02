//! File, quota, and rate checks shared by a publish and an edit.

use phux_protocol::share::path::SharePath;
use phux_protocol::share::{ShareAnswer, ShareCode};

use super::super::db;
use super::ShareStore;

impl ShareStore {
    /// An excluded path is refused before the file is read or renamed.
    pub(in crate::share) fn refuse_excluded(&self, path: &SharePath) -> Option<ShareAnswer> {
        super::excluded(path, &self.excludes).then(|| db::error(ShareCode::Forbidden))
    }

    /// Refuse a publish of `next_len` bytes when it breaks the file ceiling,
    /// the share quota, or the write rate. The rate is recorded only when
    /// the ceiling and the quota both allow the write.
    pub(in crate::share) fn admit_publish(&self, path: &str, next_len: u64) -> Option<ShareAnswer> {
        if next_len > self.file_limit {
            return Some(db::refusal(
                ShareCode::TooLarge,
                format!("file limit is {} bytes", self.file_limit),
            ));
        }
        if let Some(answer) = self.over_share(path, next_len) {
            return Some(answer);
        }
        self.over_rate(next_len)
    }

    fn over_rate(&self, bytes: u64) -> Option<ShareAnswer> {
        if super::super::rate::admit(&self.rail, bytes, self.write_rate, self.write_rate_window) {
            return None;
        }
        Some(db::refusal(
            ShareCode::TooLarge,
            format!(
                "write rate limit is {} bytes per {}s",
                self.write_rate, self.write_rate_window
            ),
        ))
    }

    fn over_share(&self, path: &str, next_len: u64) -> Option<ShareAnswer> {
        let Ok(used) = db::bytes_used(&self.db) else {
            return Some(db::error(ShareCode::Forbidden));
        };
        let old = db::file_size(&self.db, path).unwrap_or(0);
        let live = self.staged_live_bytes();
        // Live append stages are only in memory, so they are added once.
        // `old` is this path's published size, already inside `used`.
        let next = used
            .saturating_sub(old)
            .saturating_add(live)
            .saturating_add(next_len);
        (next > self.share_limit).then(|| {
            db::refusal(
                ShareCode::TooLarge,
                format!("share limit is {} bytes", self.share_limit),
            )
        })
    }
}
