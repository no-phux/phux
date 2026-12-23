//! What the server does with a pane's `phux.note/v1` write, from any writer
//! (`phux notify`, OSC 9 or 777, the ssh-agent broker): a per-pane rate
//! limit, and the `phux.note-history/v1` record of its last notes.

use std::time::{Duration, Instant};

use phux_protocol::ids::ResourceId;
use phux_protocol::note::{NoteHistory, parse_note};
use phux_protocol::wire::frame::{RESOURCE_NOTE_HISTORY_KEY, Scope};

use super::ServerState;

/// A pane earns one note this often...
const NOTE_EVERY: Duration = Duration::from_secs(1);
/// ...and may save up this many for a burst.
const NOTE_BURST: u32 = 5;

/// A pane's note allowance as a GCRA: `paid_until` is when every note it
/// has sent is paid for, at one per [`NOTE_EVERY`]. A note is due while
/// that stays within [`NOTE_BURST`] notes of now.
fn admit(paid_until: Option<Instant>, now: Instant) -> Option<Instant> {
    let paid = paid_until.map_or(now, |at| at.max(now)) + NOTE_EVERY;
    (paid <= now + NOTE_EVERY * NOTE_BURST).then_some(paid)
}

impl ServerState {
    /// Whether `pane` may post another note now. A local pane's burst past
    /// the limit is dropped, never refused: the writer gets no error.
    /// A satellite's server limits its own panes.
    pub(super) fn note_due(&mut self, pane: &ResourceId, now: Instant) -> bool {
        if matches!(pane, ResourceId::Satellite { .. }) {
            return true;
        }
        let gates = &mut self.metadata.note_gates;
        // A pane whose allowance is full again needs no entry.
        gates.retain(|_, paid| *paid > now);
        let Some(paid) = admit(gates.get(pane).copied(), now) else {
            tracing::debug!(%pane, "note dropped: past the pane's rate limit");
            return false;
        };
        gates.insert(pane.clone(), paid);
        true
    }

    /// The `phux.note-history/v1` value once `note` joins `pane`'s history,
    /// or `None` when `note` holds no showable note.
    pub(super) fn note_history_with(&self, pane: &ResourceId, note: &[u8]) -> Option<Vec<u8>> {
        if matches!(pane, ResourceId::Satellite { .. }) {
            return None;
        }
        let note = parse_note(note)?;
        let scope = Scope::Resource(pane.clone());
        let mut history: NoteHistory = self
            .metadata
            .get(&scope, RESOURCE_NOTE_HISTORY_KEY)
            .and_then(|held| serde_json::from_slice(&held).ok())
            .unwrap_or_default();
        history.push(note);
        serde_json::to_vec(&history).ok()
    }
}

#[cfg(test)]
mod tests {
    use phux_protocol::wire::frame::RESOURCE_NOTE_KEY;

    use super::*;

    #[test]
    fn a_burst_spends_the_allowance_and_time_refills_it() {
        let now = Instant::now();
        let mut paid = None;
        for _ in 0..NOTE_BURST {
            paid = admit(paid, now);
            assert!(paid.is_some(), "within the burst");
        }
        assert_eq!(admit(paid, now), None, "one past the burst");
        assert!(admit(paid, now + NOTE_EVERY).is_some(), "earned back");
        assert!(admit(paid, now + NOTE_EVERY * NOTE_BURST).is_some());
    }

    #[test]
    fn notes_past_the_limit_are_dropped_and_the_rest_kept_in_history() {
        let mut s = ServerState::new();
        let scope = Scope::Resource(ResourceId::local(3));
        let post = |s: &mut ServerState, title: &str, id: &str| {
            let note = serde_json::json!({ "title": title, "id": id });
            s.metadata_set(&scope, RESOURCE_NOTE_KEY, note.to_string().into_bytes());
        };
        post(&mut s, "build 10%", "build");
        post(&mut s, "lint ok", "lint");
        post(&mut s, "build done", "build");
        let history: Option<NoteHistory> = s
            .metadata()
            .get(&scope, RESOURCE_NOTE_HISTORY_KEY)
            .and_then(|held| serde_json::from_slice(&held).ok());
        let titles: Vec<_> = history
            .iter()
            .flat_map(|h| &h.notes)
            .map(|n| n.title.as_str())
            .collect();
        assert_eq!(titles, ["lint ok", "build done"]);
        for n in 0..NOTE_BURST {
            post(&mut s, &n.to_string(), &n.to_string());
        }
        let held = s.metadata().get(&scope, RESOURCE_NOTE_KEY);
        assert_eq!(
            held.as_deref().and_then(parse_note).map(|n| n.title),
            Some("1".to_owned()),
            "the notes past a burst of five were dropped"
        );
    }
}
