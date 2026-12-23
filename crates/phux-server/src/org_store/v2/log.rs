//! What the write-ahead file still holds, read before SQLite is let near it.
//!
//! SQLite takes a damaged frame for the end of the file and quietly forgets
//! every commit after it. A crash looks the same but for one thing: it leaves
//! nothing of the same series behind the break.
//!
//! So a file that was cut short in the middle can't be told from a crash: the
//! commits in the part that is gone are lost without a word. That it is empty,
//! or gone altogether, can be told, because the store says that one follows.
//! <https://www.sqlite.org/fileformat2.html#the_write_ahead_log>

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::error::Error;

/// The state of a write-ahead file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Log {
    /// There is none.
    Gone,
    /// It reads to its end, or to where a process died. Whether it holds any
    /// commit.
    Whole { commits: bool },
    /// Commits stand where SQLite will not find them.
    Damaged,
}

/// `path` with `end` after its whole name.
pub(super) fn beside(path: &Path, end: &str) -> PathBuf {
    let mut name = OsString::from(path);
    name.push(end);
    name.into()
}

const HEADER: usize = 32;
const FRAME_HEADER: usize = 24;

pub(super) fn read(store: &Path) -> Result<Log, Error> {
    match std::fs::read(beside(store, "-wal")) {
        Ok(bytes) => Ok(judge(&bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Log::Gone),
        Err(error) => Err(error.into()),
    }
}

fn judge(bytes: &[u8]) -> Log {
    // A process that died while it made the file wrote no frame.
    let Some((header, frames)) = bytes.split_at_checked(HEADER) else {
        return Log::Whole { commits: false };
    };
    let word = |bytes: &[u8], at: usize| {
        let word = bytes.get(at * 4..at * 4 + 4).unwrap_or_default();
        u32::from_be_bytes(word.try_into().unwrap_or_default())
    };
    let big_endian = word(header, 0) & 1 == 1;
    let mut sum = checksum((0, 0), &header[..24], big_endian);
    let size = usize::try_from(word(header, 2)).unwrap_or(0);
    let is_header = word(header, 0) & !1 == 0x377f_0682
        && sum == (word(header, 6), word(header, 7))
        && size.is_power_of_two()
        && size >= 512;
    if !is_header {
        return match frames {
            [] => Log::Whole { commits: false },
            _ => Log::Damaged,
        };
    }
    let mut commits = false;
    let mut broken = false;
    for frame in frames.chunks_exact(FRAME_HEADER + size) {
        let (head, page) = frame.split_at(FRAME_HEADER);
        // An earlier series left what follows: both numbers were others then.
        // Damage changes one of them at most.
        let same = [2, 3].map(|at| word(head, at) == word(header, at + 2));
        let is_commit = word(head, 1) != 0;
        if !broken {
            let next = checksum(checksum(sum, &head[..8], big_endian), page, big_endian);
            if same == [true, true] && next == (word(head, 4), word(head, 5)) {
                sum = next;
                commits |= is_commit;
                continue;
            }
            broken = true;
        }
        if is_commit && same.contains(&true) {
            return Log::Damaged;
        }
    }
    Log::Whole { commits }
}

fn checksum((mut a, mut b): (u32, u32), bytes: &[u8], big_endian: bool) -> (u32, u32) {
    let word = |bytes: &[u8]| {
        let bytes = bytes.try_into().unwrap_or_default();
        if big_endian {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        }
    };
    for pair in bytes.as_chunks::<8>().0 {
        a = a.wrapping_add(word(&pair[..4])).wrapping_add(b);
        b = b.wrapping_add(word(&pair[4..])).wrapping_add(a);
    }
    (a, b)
}
