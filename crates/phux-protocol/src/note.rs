//! The `phux.note/v1` record: the latest note a program posted for its pane
//! with `phux notify`. Each note replaces the last, so "90%" can become
//! "done" without stacking.
//!
//! The server keeps the last few in the pane's `phux.note-history/v1`
//! record, where a note replaces the earlier one with its `id`.
//!
//! Any local client can write the key, so a reader bounds its size, drops
//! control characters, and reads a newer level word as `info`.

/// The largest record a reader accepts.
pub const MAX_NOTE_BYTES: usize = 4 * 1024;

/// How much a note matters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NoteLevel {
    /// `warn`.
    Warn,
    /// `error`.
    Error,
    /// `info`, and any newer word.
    #[default]
    #[serde(other)]
    Info,
}

/// One note.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Note {
    /// How much it matters.
    #[serde(default)]
    pub level: NoteLevel,
    /// What it says, on one line.
    pub title: String,
    /// More detail.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// Unix milliseconds when it was posted, so the same words posted twice
    /// still change the value.
    #[serde(default)]
    pub at: u64,
    /// The program asked for a desktop notification (OSC 9 or 777): it
    /// notifies out of sight whatever its level.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub notify: bool,
    /// A later note with the same id replaces this one in the history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

impl Note {
    /// Whether it also notifies when its pane is out of sight: a `warn` or
    /// `error` note, or one a program posted as a notification.
    #[must_use]
    pub fn alerts(&self) -> bool {
        self.notify || self.level != NoteLevel::Info
    }
}

/// The note `bytes` holds, or `None` when it holds no showable note.
#[must_use]
pub fn parse_note(bytes: &[u8]) -> Option<Note> {
    if bytes.len() > MAX_NOTE_BYTES {
        return None;
    }
    let mut note: Note = serde_json::from_slice(bytes).ok()?;
    note.title = clean(&note.title);
    note.body = note.body.as_deref().map(clean).filter(|b| !b.is_empty());
    note.id = note.id.as_deref().map(clean).filter(|id| !id.is_empty());
    (!note.title.is_empty()).then_some(note)
}

/// Most notes a `phux.note-history/v1` record holds.
pub const NOTE_HISTORY_LEN: usize = 5;

/// The `phux.note-history/v1` record: a pane's last notes, oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NoteHistory {
    /// Oldest first.
    pub notes: Vec<Note>,
}

impl NoteHistory {
    /// Add `note` as the newest: it replaces the note with its id, and the
    /// oldest go past [`NOTE_HISTORY_LEN`].
    pub fn push(&mut self, note: Note) {
        if let Some(id) = &note.id {
            self.notes.retain(|held| held.id.as_ref() != Some(id));
        }
        self.notes.push(note);
        let excess = self.notes.len().saturating_sub(NOTE_HISTORY_LEN);
        self.notes.drain(..excess);
    }
}

fn clean(text: &str) -> String {
    let flat: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    flat.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_phux_notify_writes_and_nothing_unsafe() {
        let note = Note {
            level: NoteLevel::Warn,
            title: "build".to_owned(),
            body: Some("90%".to_owned()),
            at: 1,
            notify: false,
            id: Some("build".to_owned()),
        };
        let bytes = serde_json::to_vec(&note).unwrap_or_default();
        assert_eq!(parse_note(&bytes), Some(note));
        let newer = parse_note(br#"{"level":"fatal","title":"t"}"#);
        assert_eq!(newer.map(|n| n.level), Some(NoteLevel::Info));
        let dirty = parse_note(b"{\"title\":\"a\\u001b[2Jb\",\"body\":\"\\n\"}");
        assert_eq!(
            dirty.map(|n| (n.title, n.body)),
            Some(("a [2Jb".to_owned(), None))
        );
        assert_eq!(parse_note(br#"{"title":"  "}"#), None);
        assert_eq!(parse_note(b"not json"), None);
        let huge = format!(r#"{{"title":"{}"}}"#, "x".repeat(MAX_NOTE_BYTES));
        assert_eq!(parse_note(huge.as_bytes()), None);
        let blank_id = parse_note(br#"{"title":"t","id":" \u0007 "}"#);
        assert_eq!(blank_id.map(|n| n.id), Some(None));
    }

    #[test]
    fn history_keeps_the_last_few_and_one_per_id() {
        let note = |title: &str, id: Option<&str>| Note {
            level: NoteLevel::Info,
            title: title.to_owned(),
            body: None,
            at: 0,
            notify: false,
            id: id.map(str::to_owned),
        };
        let mut history = NoteHistory::default();
        history.push(note("build 10%", Some("build")));
        history.push(note("hello", None));
        history.push(note("hello", None));
        history.push(note("build done", Some("build")));
        let titles = |h: &NoteHistory| h.notes.iter().map(|n| n.title.clone()).collect::<Vec<_>>();
        assert_eq!(titles(&history), ["hello", "hello", "build done"]);
        for n in 0..NOTE_HISTORY_LEN {
            history.push(note(&n.to_string(), None));
        }
        assert_eq!(titles(&history), ["0", "1", "2", "3", "4"]);
    }
}
