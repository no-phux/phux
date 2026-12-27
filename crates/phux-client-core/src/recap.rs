//! The `phux.recap/v1` record: what a finished agent's turn did.
//!
//! Its integration hook writes it when the turn stops: the agent's own last
//! message, trimmed, and how its git working directory differs from `HEAD`
//! (`git diff --numstat`, run on the host, never on a client). No row
//! without a repository.

use serde::{Deserialize, Serialize};

/// The largest `phux.recap/v1` payload a reader accepts.
pub const MAX_RECAP_BYTES: usize = 4 * 1024;

/// The most characters of the agent's last message a recap keeps.
pub const RECAP_MESSAGE_CHARS: usize = 600;

/// What a finished turn did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recap {
    /// The agent's last message, on one line.
    pub message: String,
    /// Its working directory's changes; `None` outside a git repository.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff: Option<DiffStat>,
}

/// `git diff --numstat` summed: files changed, lines added and deleted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffStat {
    pub files: u64,
    pub added: u64,
    pub deleted: u64,
}

impl Recap {
    /// Decode a payload; `None` when oversized, malformed or empty.
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > MAX_RECAP_BYTES {
            return None;
        }
        let recap: Self = serde_json::from_slice(bytes).ok()?;
        (!recap.message.trim().is_empty() || recap.diff.is_some()).then_some(recap)
    }
}

impl DiffStat {
    /// Sum `git diff --numstat` output. A binary file (`-\t-\tpath`) counts
    /// as changed with no lines.
    #[must_use]
    pub fn from_numstat(numstat: &str) -> Self {
        let mut stat = Self::default();
        for line in numstat.lines() {
            let mut fields = line.splitn(3, '\t');
            let (Some(added), Some(deleted), Some(_)) =
                (fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            stat.files += 1;
            stat.added += added.parse::<u64>().unwrap_or(0);
            stat.deleted += deleted.parse::<u64>().unwrap_or(0);
        }
        stat
    }

    /// `1 file changed +1 −1`; `None` when nothing changed.
    #[must_use]
    pub fn words(&self) -> Option<String> {
        let noun = if self.files == 1 { "file" } else { "files" };
        (self.files > 0).then(|| {
            format!(
                "{} {noun} changed +{} \u{2212}{}",
                self.files, self.added, self.deleted
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numstat_sums_files_and_lines_and_counts_binaries() {
        let stat = DiffStat::from_numstat("1\t1\tsrc/money.ts\n10\t0\tnew.rs\n-\t-\tlogo.png\n");
        assert_eq!(
            stat,
            DiffStat {
                files: 3,
                added: 11,
                deleted: 1
            }
        );
        assert_eq!(
            stat.words().as_deref(),
            Some("3 files changed +11 \u{2212}1")
        );
        let one = DiffStat::from_numstat("1\t1\tsrc/money.ts\n");
        assert_eq!(one.words().as_deref(), Some("1 file changed +1 \u{2212}1"));
        assert_eq!(DiffStat::from_numstat("").words(), None);
    }

    #[test]
    fn a_recap_round_trips_and_refuses_junk() -> Result<(), serde_json::Error> {
        let recap = Recap {
            message: "Fixed the rounding.".into(),
            diff: Some(DiffStat {
                files: 1,
                added: 1,
                deleted: 1,
            }),
        };
        let bytes = serde_json::to_vec(&recap)?;
        assert_eq!(Recap::parse(&bytes), Some(recap));
        assert_eq!(
            Recap::parse(br#"{"message":"done"}"#).map(|r| r.diff),
            Some(None),
            "no repository, no row"
        );
        assert!(Recap::parse(br#"{"message":"  "}"#).is_none());
        assert!(Recap::parse(b"not json").is_none());
        assert!(Recap::parse(&vec![b' '; MAX_RECAP_BYTES + 1]).is_none());
        Ok(())
    }
}
