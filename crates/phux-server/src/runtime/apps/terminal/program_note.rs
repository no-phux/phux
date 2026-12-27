//! `notifications.from-programs = "notes"` (the default): OSC 9 and OSC 777
//! from a pane become its `phux.note/v1` record, the one `phux notify`
//! writes, marked `notify` because the program asked for a notification.

#[cfg(test)]
mod tests {
    use phux_client_core::note::{MAX_NOTE_BYTES, NoteLevel, parse_note};

    use super::*;

    fn note(title: &str, body: &str) -> ProgramNote {
        ProgramNote {
            title: title.to_owned(),
            body: body.to_owned(),
        }
    }

    #[test]
    fn clients_read_what_osc_9_and_777_become() {
        let read = |n: &ProgramNote| note_json(n, 7).and_then(|v| parse_note(&v));
        let osc9 = read(&note("", "formatted 3 files")).expect("osc 9");
        assert_eq!(
            (
                osc9.alerts(),
                osc9.level,
                osc9.title.as_str(),
                osc9.body,
                osc9.at
            ),
            (true, NoteLevel::Info, "formatted 3 files", None, 7)
        );
        let osc777 = read(&note("build", "failed\nbadly")).expect("osc 777");
        assert_eq!(osc777.body.as_deref(), Some("failed badly"));
        assert_eq!(note_json(&note(" ", "\t"), 7), None);
        let worst = "\u{1}".repeat(4096);
        let huge = note_json(&note(&"\"".repeat(4096), &worst), 7).expect("clipped");
        assert!(huge.len() <= MAX_NOTE_BYTES);
        assert!(parse_note(&huge).is_some());
    }
}
