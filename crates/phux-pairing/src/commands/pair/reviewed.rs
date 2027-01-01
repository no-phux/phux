//! What a block runs, in lines that a person reads before they agree.

use phux_protocol::v2::host::Reviewed;

/// What a person reads. Nothing in it can act on their terminal.
pub fn what_it_runs(read: &Reviewed) -> Vec<String> {
    let shown = |text: &String| phux_core::escape_command(std::slice::from_ref(text));
    let argv = Some(phux_core::escape_command(&read.argv));
    let mut lines: Vec<_> = argv.filter(|argv| !argv.is_empty()).into_iter().collect();
    let folder = read.directory.as_ref();
    lines.extend(folder.map(|folder| format!("in {}", shown(folder))));
    if !read.env_names.is_empty() {
        let names = phux_core::escape_command(&read.env_names);
        lines.push(format!("with these set in its environment: {names}"));
    }
    lines.extend(read.note.as_ref().map(shown));
    let whole = read.whole.iter().flat_map(|whole| whole.lines());
    lines.extend(whole.map(phux_protocol::text::plain_message));
    if lines.is_empty() {
        lines.push("what it was made with, which it does not say".to_owned());
    }
    lines
}

#[cfg(test)]
mod tests {
    use phux_protocol::v2::Revision;

    use super::*;

    #[test]
    fn what_a_person_reads_is_whole_and_harmless() {
        let read = Reviewed {
            argv: vec!["make".into(), "\u{1b}[2J".into()],
            directory: Some("/a b".into()),
            env_names: vec!["TOKEN".into()],
            note: Some("it\nbegins".into()),
            whole: None,
            is_cut: false,
            needs_owner: true,
            may_agree: true,
            why_not: None,
            revision: Revision(1),
            options_digest: [0; 32],
        };
        let lines = what_it_runs(&read);
        assert_eq!(lines.len(), 4);
        assert!(lines[0].starts_with("make ") && lines[0].contains("[2J"));
        assert!(!lines.concat().contains(char::is_control), "{lines:?}");
        assert!(lines[1].contains("/a b") && lines[2].ends_with("TOKEN"));

        let read = Reviewed {
            note: Some("https://a.b/…".into()),
            whole: Some("https://a.b/?do=\u{1b}[2J\u{202e}it".into()),
            ..read
        };
        let lines = what_it_runs(&read);
        // One doesn't stand in for the other: a note may warn.
        assert_eq!(lines.len(), 5);
        let last = lines.last().cloned().unwrap_or_default();
        assert!(last.contains("?do=") && last.ends_with("it"), "{last}");
        assert!(!last.contains(['\u{1b}', '\u{202e}']), "{last}");
    }
}
