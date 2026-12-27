//! What a person and an agent said to each other, whichever protocol told it:
//! how much of it is kept, and its lines as the phone draws them.

use phux_client_core::session::agent_transcript::{TranscriptEntry, TranscriptRole};

/// Entries kept per agent session, oldest dropped first.
// ponytail: a flat cap; page older entries from the server if a phone wants them.
pub(crate) const KEEP: usize = 512;

/// Take newer entries: one whose id is there replaces that one.
pub(crate) fn keep(
    kept: &mut Vec<TranscriptEntry>,
    entries: impl IntoIterator<Item = TranscriptEntry>,
) {
    for entry in entries {
        match kept.iter_mut().find(|earlier| earlier.id == entry.id) {
            Some(earlier) => *earlier = entry,
            None => kept.push(entry),
        }
    }
    let over = kept.len().saturating_sub(KEEP);
    kept.drain(..over);
}

/// One line of the conversation as the phone draws it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Row<'a> {
    User(&'a str),
    /// Consecutive tool calls, folded under one row keyed by the first.
    Worked(Vec<&'a TranscriptEntry>),
    Assistant(&'a str),
    Notice(&'a str),
}

/// The entries as rows: tool runs folded, reasoning left out.
pub(crate) fn rows(entries: &[TranscriptEntry]) -> Vec<Row<'_>> {
    let mut rows = Vec::new();
    for entry in entries {
        let row = match entry.role {
            TranscriptRole::Tool => {
                if let Some(Row::Worked(steps)) = rows.last_mut() {
                    steps.push(entry);
                    continue;
                }
                Row::Worked(vec![entry])
            }
            TranscriptRole::Thinking => continue,
            TranscriptRole::User => Row::User(&entry.text),
            TranscriptRole::Assistant => Row::Assistant(&entry.text),
            TranscriptRole::System => Row::Notice(&entry.text),
        };
        rows.push(row);
    }
    rows
}
