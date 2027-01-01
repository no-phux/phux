//! Keeps the audit log, in a process that has its key and no network.

use std::io;
use std::path::Path;
use std::time::Duration;

use jiff::Timestamp;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::UnixStream;
use tokio::net::unix::OwnedWriteHalf;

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
        loop {
            let goes_on = tokio::select! {
                read = from.read_buf(&mut bytes) => {
                    matches!(read, Ok(1..)) && kept.hear(&mut bytes)?
                }
                () = tokio::time::sleep(to_next_minute()) => {
                    kept.at(Timestamp::now())?;
                    true
                }
            };
            if !goes_on {
                kept.settle()?;
            }
            if let Some(wrote) = kept.news() {
                say(&mut to, &FromLog::Wrote { wrote }).await;
            }
            if !goes_on {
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
fn to_next_minute() -> Duration {
    let into = Timestamp::now().as_second().rem_euclid(60);
    Duration::from_secs(u64::try_from(60 - into).unwrap_or(60))
}

struct Kept {
    log: AuditLog,
    /// The last line that was read.
    last: u64,
    /// The first line that is only counted so far.
    counted: Option<u64>,
    /// The last that the server knows of.
    said: u64,
    /// Lines that were no good since that was last written down.
    unread: u64,
    /// The rest of a line that is too long is passed over.
    passes_over: bool,
}

impl Kept {
    const fn new(log: AuditLog) -> Self {
        Self {
            log,
            last: 0,
            counted: None,
            said: 0,
            unread: 0,
            passes_over: false,
        }
    }

    /// Take the whole lines out of `bytes`. `false` when it ends.
    fn hear(&mut self, bytes: &mut Vec<u8>) -> io::Result<bool> {
        while let Some(end) = bytes.iter().position(|byte| *byte == b'\n') {
            let rest = bytes.split_off(end + 1);
            let line = std::mem::replace(bytes, rest);
            if std::mem::take(&mut self.passes_over) {
                continue;
            }
            if line.len() > LONGEST {
                self.unread += 1;
                continue;
            }
            if !self.line(&line)? {
                return Ok(false);
            }
        }
        if bytes.len() >= LONGEST {
            self.unread += u64::from(!self.passes_over);
            self.passes_over = true;
            bytes.clear();
        }
        Ok(true)
    }

    fn line(&mut self, line: &[u8]) -> io::Result<bool> {
        match serde_json::from_slice(line) {
            Ok(ToLog::Reads { reads }) => self.log.keeps_reads(reads),
            Ok(ToLog::Record { record }) => {
                let at = Timestamp::from_millisecond(record.at);
                match at {
                    Ok(at) if record.n > self.last => {
                        self.write(record.n, |log| {
                            log.append_at(record.entry, record.client, record.folds, at)
                        })?;
                    }
                    // It has that one already.
                    Ok(_) => {}
                    Err(_) => self.no_good(Some(record.n)),
                }
            }
            Ok(ToLog::Missing { missing }) if missing.n > self.last => {
                let entry = left_out("missing", missing.count, Some((missing.from, missing.to)));
                self.write(missing.n, |log| {
                    log.append_at(entry, None, false, Timestamp::now())
                })?;
            }
            Ok(ToLog::Missing { .. }) => {}
            Ok(ToLog::Ends { ends }) => return Ok(!ends),
            Err(_) => self.no_good(number_in(line)),
        }
        Ok(true)
    }

    fn no_good(&mut self, number: Option<u64>) {
        self.unread += 1;
        self.last = self.last.max(number.unwrap_or(0));
    }

    fn write(
        &mut self,
        number: u64,
        write: impl FnOnce(&mut AuditLog) -> io::Result<()>,
    ) -> io::Result<()> {
        let before = self.log.times_settled();
        write(&mut self.log)?;
        self.last = number;
        if self.log.times_settled() != before {
            self.counted = None;
        }
        if self.log.only_counts() {
            self.counted.get_or_insert(number);
        }
        Ok(())
    }

    /// Write what was counted in the minutes before `now`.
    fn at(&mut self, now: Timestamp) -> io::Result<()> {
        self.log.flush_due_at(now)?;
        if !self.log.only_counts() {
            self.counted = None;
        }
        let unread = std::mem::take(&mut self.unread);
        if unread > 0 {
            tracing::error!(unread, "lines for the audit log can't be read");
            let entry = left_out("unread", unread, None);
            self.log.append_at(entry, None, false, now)?;
        }
        Ok(())
    }

    /// Write all that there is.
    fn settle(&mut self) -> io::Result<()> {
        self.at(Timestamp::now())?;
        self.log.flush_summaries()?;
        self.counted = None;
        self.log.sync()
    }

    /// Up to where nothing is needed again, if that is news.
    fn news(&mut self) -> Option<u64> {
        let wrote = self.counted.map_or(self.last, |first| first - 1);
        let wrote = wrote.max(self.said);
        (std::mem::replace(&mut self.said, wrote) != wrote).then_some(wrote)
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
