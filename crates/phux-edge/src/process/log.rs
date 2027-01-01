//! Keeps the audit log, in a process that has its key and no network.

use std::io;
use std::path::Path;
use std::time::Duration;

use jiff::Timestamp;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::UnixStream;
use tokio::net::unix::OwnedWriteHalf;
use tokio::time::Instant;

use super::log_words::{FromLog, LONGEST, ToLog, number_in};
use crate::audit::{AuditActor, AuditLog, AuditReads, Entry, Kind, Outcome, format_ts};

/// Keep the log in `dir` until the server says that it ends, or is gone.
///
/// # Errors
///
/// It can't be written, which the server has heard. What it was not told of as
/// written it has to say again to the next one.
pub async fn keep(words: UnixStream, dir: &Path, build: &str) -> io::Result<()> {
    let (mut from, mut to) = words.into_split();
    let log = build.to_owned();
    say(&mut to, &FromLog::Log { log }).await;
    let kept = async {
        // It waits for a while for the log before it to let go.
        let log = AuditLog::open_with_reads(dir, AuditReads::default())?;
        let mut kept = Kept::new(log);
        let mut bytes = Vec::new();
        // It stays where it is however much is read before it.
        let mut minute = next_minute();
        loop {
            let goes_on = tokio::select! {
                read = from.read_buf(&mut bytes) => match read {
                    Ok(1..) => kept.hear(&mut bytes),
                    _ => Ok(false),
                },
                () = tokio::time::sleep_until(minute) => {
                    minute = next_minute();
                    kept.at(Timestamp::now()).map(|()| true)
                }
            };
            let goes_on = goes_on.and_then(|goes_on| {
                if !goes_on {
                    kept.settle()?;
                }
                Ok(goes_on)
            });
            // Also when the next one failed, or the server says these again.
            if let Some(news) = kept.news() {
                say(&mut to, &news).await;
            }
            if !goes_on? {
                return Ok(());
            }
        }
    };
    let kept: io::Result<()> = kept.await;
    if let Err(why) = &kept {
        let failed = why.to_string();
        say(&mut to, &FromLog::Failed { failed }).await;
    }
    kept
}

/// One that is gone hears nothing, and then there is nothing more to read.
async fn say(to: &mut OwnedWriteHalf, word: &FromLog) {
    if let Ok(mut line) = serde_json::to_vec(word) {
        line.push(b'\n');
        drop(to.write_all(&line).await);
    }
}

/// What is counted goes by the minute.
fn next_minute() -> Instant {
    let into = Timestamp::now().as_second().rem_euclid(60);
    Instant::now() + Duration::from_secs(u64::try_from(60 - into).unwrap_or(60))
}

struct Kept {
    log: AuditLog,
    /// The last line that was read.
    last: u64,
    /// The lines that are only counted so far, and the server does not know it.
    counted: Vec<u64>,
    /// Whether it knows of some.
    knows_counted: bool,
    /// Whether those are written now.
    is_settled: bool,
    /// The last line that the server knows of.
    said: u64,
    /// Lines that were no good, until that is written down.
    unread: u64,
    /// Lines whose number was not above the last one, until the same.
    old: u64,
    /// The last line before the first of those.
    before_left: Option<u64>,
    /// The rest of a line that is too long is passed over.
    passes_over: bool,
}

impl Kept {
    const fn new(log: AuditLog) -> Self {
        Self {
            log,
            last: 0,
            counted: Vec::new(),
            knows_counted: false,
            is_settled: false,
            said: 0,
            unread: 0,
            old: 0,
            before_left: None,
            passes_over: false,
        }
    }

    /// Take the whole lines out of `bytes`, and write down how many of them are
    /// left out. `false` when it ends.
    fn hear(&mut self, bytes: &mut Vec<u8>) -> io::Result<bool> {
        let goes_on = self.lines(bytes)?;
        self.note("unread", |kept| &mut kept.unread)?;
        self.note("old", |kept| &mut kept.old)?;
        self.before_left = None;
        Ok(goes_on)
    }

    fn lines(&mut self, bytes: &mut Vec<u8>) -> io::Result<bool> {
        while let Some(end) = bytes.iter().position(|byte| *byte == b'\n') {
            let rest = bytes.split_off(end + 1);
            let line = std::mem::replace(bytes, rest);
            if std::mem::take(&mut self.passes_over) {
                continue;
            }
            if line.len() > LONGEST {
                self.no_good(None);
                continue;
            }
            if !self.line(&line)? {
                return Ok(false);
            }
        }
        if bytes.len() >= LONGEST {
            if !std::mem::replace(&mut self.passes_over, true) {
                self.no_good(None);
            }
            bytes.clear();
        }
        Ok(true)
    }

    fn line(&mut self, line: &[u8]) -> io::Result<bool> {
        match serde_json::from_slice(line) {
            Ok(ToLog::Reads { reads }) => self.log.keeps_reads(reads),
            Ok(ToLog::Record { record }) => match Timestamp::from_millisecond(record.at) {
                Ok(_) if record.n <= self.last => self.is_old(),
                Ok(at) => self.write(record.n, |log| {
                    log.append_at(record.entry, record.client, record.folds, at)
                })?,
                Err(_) => self.no_good(Some(record.n)),
            },
            Ok(ToLog::Missing { missing }) if missing.n <= self.last => self.is_old(),
            Ok(ToLog::Missing { missing }) => {
                let entry = left_out("missing", missing.count, Some((missing.from, missing.to)));
                self.write(missing.n, |log| {
                    log.append_at(entry, None, false, Timestamp::now())
                })?;
            }
            Ok(ToLog::Ends { ends }) => return Ok(!ends),
            Err(_) => self.no_good(number_in(line)),
        }
        Ok(true)
    }

    /// The number of such a line counts only where it is the next one. With
    /// another, all that come after it could seem to be old.
    fn no_good(&mut self, number: Option<u64>) {
        self.unread += 1;
        self.before_left.get_or_insert(self.last);
        if let Some(next) = number.filter(|number| number.checked_sub(1) == Some(self.last)) {
            self.last = next;
        }
    }

    fn is_old(&mut self) {
        self.old += 1;
        self.before_left.get_or_insert(self.last);
    }

    /// Write down how many were left out, if any were.
    fn note(&mut self, what: &str, of: fn(&mut Self) -> &mut u64) -> io::Result<()> {
        let count = *of(self);
        if count == 0 {
            return Ok(());
        }
        tracing::error!(count, what, "lines for the audit log are left out");
        let entry = left_out(what, count, None);
        self.append(None, |log| {
            log.append_at(entry, None, false, Timestamp::now())
        })?;
        *of(self) = 0;
        Ok(())
    }

    fn write(
        &mut self,
        number: u64,
        write: impl FnOnce(&mut AuditLog) -> io::Result<()>,
    ) -> io::Result<()> {
        self.append(Some(number), write)?;
        self.last = number;
        Ok(())
    }

    /// That can also write what was counted before.
    fn append(
        &mut self,
        number: Option<u64>,
        write: impl FnOnce(&mut AuditLog) -> io::Result<()>,
    ) -> io::Result<()> {
        let before = self.log.times();
        write(&mut self.log)?;
        let now = self.log.times();
        if now.0 != before.0 {
            self.counted.clear();
            self.is_settled = true;
        }
        if now.1 != before.1 {
            self.counted.extend(number);
        }
        Ok(())
    }

    /// Write what was counted in the minutes before `now`.
    fn at(&mut self, now: Timestamp) -> io::Result<()> {
        self.append(None, |log| log.flush_due_at(now))
    }

    /// Write all that there is.
    fn settle(&mut self) -> io::Result<()> {
        self.append(None, AuditLog::flush_summaries)?;
        self.log.sync()
    }

    /// What is written now, if that is news.
    fn news(&mut self) -> Option<FromLog> {
        let wrote = self
            .before_left
            .map_or(self.last, |left| left.min(self.last));
        let wrote = wrote.max(self.said);
        let counted = std::mem::take(&mut self.counted);
        let settled = std::mem::take(&mut self.is_settled) && self.knows_counted;
        let is_further = std::mem::replace(&mut self.said, wrote) != wrote;
        self.knows_counted = !counted.is_empty() || (self.knows_counted && !settled);
        (is_further || settled || !counted.is_empty()).then_some(FromLog::Wrote {
            wrote,
            counted,
            settled,
        })
    }
}

/// So many are not in the log, as a summary that says only how many.
fn left_out(what: &str, count: u64, when: Option<(i64, i64)>) -> Entry {
    let time = |ms| Timestamp::from_millisecond(ms).ok().map(format_ts);
    Entry {
        kind: Kind::CommandSummary,
        actor: AuditActor::server(),
        action: what.to_owned(),
        target: None,
        outcome: Outcome::Allowed,
        detail: serde_json::json!({
            "client": null,
            "count": count,
            "first_ts": when.and_then(|(from, _)| time(from)),
            "last_ts": when.and_then(|(_, to)| time(to)),
        }),
    }
}
