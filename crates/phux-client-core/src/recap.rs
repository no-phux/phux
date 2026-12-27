//! The `phux.recap/v1` record: what a finished agent's turn did.
//!
//! Its integration hook writes it when the turn stops: the agent's own last
//! message, trimmed, and how its git working directory differs from `HEAD`
//! (`git diff --numstat`, run on the host, never on a client). No row
//! without a repository.

use serde::{Deserialize, Serialize};

/// The largest `phux.recap/v1` payload a reader accepts.
pub const MAX_RECAP_BYTES: usize = 4 * 1024;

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
    fn a_diff_reads_as_files_and_lines() {
        let words = |files, added, deleted| {
            DiffStat {
                files,
                added,
                deleted,
            }
            .words()
        };
        assert_eq!(
            words(3, 11, 1).as_deref(),
            Some("3 files changed +11 \u{2212}1")
        );
        assert_eq!(
            words(1, 1, 1).as_deref(),
            Some("1 file changed +1 \u{2212}1")
        );
        assert_eq!(words(0, 0, 0), None);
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
