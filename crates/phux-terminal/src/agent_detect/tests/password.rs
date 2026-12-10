use super::*;

fn shell(password: bool) -> PaneOccupant {
    PaneOccupant {
        foreground: "sudo".to_owned(),
        is_pane_shell: false,
        background: false,
        password,
        icon: None,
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
    h.detector.observe_password(Some(true));
    assert_eq!(send(&mut h), None, "no record yet to rewrite");
    h.detector.occupant.observe(shell(false));
    assert_eq!(send(&mut h), Some(shell(false)));

    h.detector.observe_password(Some(false));
    assert_eq!(send(&mut h), None, "the record already says no prompt");
    h.detector.observe_password(Some(true));
    assert_eq!(send(&mut h), Some(shell(true)), "the prompt began");
    h.detector.observe_password(Some(true));
    h.detector.observe_password(None);
    assert_eq!(send(&mut h), None, "unchanged, then unreadable");
    h.detector.observe_password(Some(false));
    assert_eq!(send(&mut h), Some(shell(false)), "the prompt ended");
}

/// A reading taken before the record exists joins the record when it
/// comes, and a record waiting unsent carries the newest reading.
#[test]
fn a_reading_joins_the_next_record() {
    let mut h = Harness::unidentified();
    h.detector.occupant.observe(shell(false));
    h.detector.observe_password(Some(true));
    assert_eq!(
        send(&mut h),
        Some(shell(true)),
        "the pending record took it"
    );
}
