//! `RUNE_SOAK_JSON=FILE`: what the release soak
//! (`crates/phux-server/examples/release_soak`) reads from a headless
//! window. Its producer writes `SQ<12 digits>.` tokens into a full-screen
//! pane; this keeps the newest token the last painted terminal frame shows,
//! and when that token last grew, and rewrites `FILE` every second:
//!
//! `{"elapsed_ms":N,"high":N,"advanced_ms":N,"frames":N,"last_seq":N}`
//!
//! The soak judges it: `high` never falls, `advanced_ms` stays recent, and
//! `elapsed_ms` keeps moving (a hung window stops rewriting the file).
//! Off, and free, unless the variable is set.

use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use phux_client_runtime::publication::GridFrame;

static ON: LazyLock<bool> = LazyLock::new(|| super::path_from("RUNE_SOAK_JSON").is_some());
static HIGH: AtomicU64 = AtomicU64::new(0);
static ADVANCED_MS: AtomicU64 = AtomicU64::new(0);
static FRAMES: AtomicU64 = AtomicU64::new(0);
static LAST_SEQ: AtomicU64 = AtomicU64::new(0);

/// A terminal frame was built for painting: note its newest token.
pub(crate) fn painted(frame: &GridFrame) {
    if !*ON {
        return;
    }
    let high = (0..frame.rows)
        .map(|row| newest_token(&frame.row_text(row)))
        .max()
        .unwrap_or(0);
    if high > HIGH.swap(high, Ordering::Relaxed) {
        ADVANCED_MS.store(elapsed_ms(), Ordering::Relaxed);
    }
    FRAMES.fetch_add(1, Ordering::Relaxed);
    LAST_SEQ.store(frame.last_seq, Ordering::Relaxed);
}

fn elapsed_ms() -> u64 {
    u64::try_from(super::STARTED.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// The largest `SQ<12 digits>.` token in `text`, or 0.
fn newest_token(text: &str) -> u64 {
    text.match_indices("SQ")
        .filter_map(|(at, _)| {
            let digits = text.get(at + 2..at + 15)?.strip_suffix('.')?;
            if !digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            digits.parse().ok()
        })
        .max()
        .unwrap_or(0)
}

/// Keep `RUNE_SOAK_JSON`'s file current while the window runs.
#[expect(
    clippy::print_stderr,
    reason = "a bad soak path is reported where the soak launched it"
)]
pub(crate) fn report_to_file() {
    let Some(path) = super::path_from("RUNE_SOAK_JSON") else {
        return;
    };
    std::thread::spawn(move || {
        loop {
            let load = |n: &AtomicU64| n.load(Ordering::Relaxed);
            let report = format!(
                r#"{{"elapsed_ms":{},"high":{},"advanced_ms":{},"frames":{},"last_seq":{}}}"#,
                elapsed_ms(),
                load(&HIGH),
                load(&ADVANCED_MS),
                load(&FRAMES),
                load(&LAST_SEQ),
            );
            // Renamed into place, so a reader never sees half a report.
            let tmp = path.with_extension("tmp");
            if let Err(error) =
                std::fs::write(&tmp, report).and_then(|()| std::fs::rename(&tmp, &path))
            {
                eprintln!("RUNE_SOAK_JSON {}: {error}", path.display());
                return;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::newest_token;

    #[test]
    fn finds_the_largest_whole_token() {
        assert_eq!(newest_token("SQ000000000012.  SQ000000000009."), 12);
        assert_eq!(newest_token("xSQ000000000003.SQ00000000"), 3);
        assert_eq!(newest_token("SQ00000000000x. SQ000000000001"), 0);
        assert_eq!(newest_token("plain text"), 0);
    }
}
