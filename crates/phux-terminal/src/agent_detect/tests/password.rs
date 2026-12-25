use super::*;
use phux_resource::proc_query::LineModes;

fn shell(password: bool) -> PaneOccupant {
    PaneOccupant {
        foreground: "sudo".to_owned(),
        is_pane_shell: false,
        background: false,
        password,
        line_mode: password,
        icon: None,
        script: None,
        host: false,
        group: 0,
    }
}

/// A tty reading: a password prompt is line mode with echo off.
const fn prompt(password: bool) -> LineModes {
    LineModes {
        line: password,
        password,
    }
}

/// Take the pending record and mark it sent, as the actor does.
fn send(h: &mut Harness) -> Option<PaneOccupant> {
    let record = h.detector.occupant.take()?;
    h.detector.occupant.sent(record.clone());
    Some(record)
}

/// A prompt's echo-off rewrites the occupant record at once, its end
/// rewrites it back, and an unchanged or unreadable tty sends nothing.
#[test]
fn a_password_prompt_rewrites_the_occupant_record_on_each_edge() {
    let mut h = Harness::unidentified();
    h.detector.observe_line_modes(Some(prompt(true)));
    assert_eq!(send(&mut h), None, "no record yet to rewrite");
    h.detector.occupant.observe(shell(false));
    assert_eq!(send(&mut h), Some(shell(false)));

    h.detector.observe_line_modes(Some(prompt(false)));
    assert_eq!(send(&mut h), None, "the record already says no prompt");
    h.detector.observe_line_modes(Some(prompt(true)));
    assert_eq!(send(&mut h), Some(shell(true)), "the prompt began");
    h.detector.observe_line_modes(Some(prompt(true)));
    h.detector.observe_line_modes(None);
    assert_eq!(send(&mut h), None, "unchanged, then unreadable");
    h.detector.observe_line_modes(Some(prompt(false)));
    assert_eq!(send(&mut h), Some(shell(false)), "the prompt ended");
}

/// A reading taken before the record exists joins the record when it
/// comes, and a record waiting unsent carries the newest reading.
#[test]
fn a_reading_joins_the_next_record() {
    let mut h = Harness::unidentified();
    h.detector.occupant.observe(shell(false));
    h.detector.observe_line_modes(Some(prompt(true)));
    assert_eq!(
        send(&mut h),
        Some(shell(true)),
        "the pending record took it"
    );
}

/// A shell running `read` (line mode, echo on) rewrites the record with
/// `line_mode`, and its line editor back at the prompt rewrites it back.
#[test]
fn a_line_read_rewrites_the_occupant_record() {
    let mut h = Harness::unidentified();
    h.detector.occupant.observe(shell(false));
    assert_eq!(send(&mut h), Some(shell(false)));
    let read = LineModes {
        line: true,
        password: false,
    };
    h.detector.observe_line_modes(Some(read));
    let reading = PaneOccupant {
        line_mode: true,
        ..shell(false)
    };
    assert_eq!(send(&mut h), Some(reading), "the shell reads a line");
    h.detector.observe_line_modes(Some(prompt(false)));
    assert_eq!(send(&mut h), Some(shell(false)), "back at its line editor");
}
