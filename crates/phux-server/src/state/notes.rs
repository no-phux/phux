//! What the server does with a pane's `phux.note/v1` write, from any writer
//! (`phux notify`, OSC 9 or 777, the ssh-agent broker): a per-pane rate
//! limit, and the `phux.note-history/v1` record of its last notes.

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
