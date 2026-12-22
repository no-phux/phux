use super::*;

mod delivery;
mod dismiss;
mod focused_alerts;
mod handoff;

#[test]
fn a_decision_takes_the_platforms_exact_chord() {
    let cmd = Mods {
        cmd: true,
        ..Mods::default()
    };
    let cmd_shift = Mods { shift: true, ..cmd };
    let alt = Mods {
        alt: true,
        ..cmd_shift
    };
    assert!(decision_chord(cmd, true));
    assert!(!decision_chord(cmd_shift, true));
    assert!(decision_chord(cmd_shift, false));
    assert!(!decision_chord(cmd, false));
    for macos in [true, false] {
        assert!(!decision_chord(Mods::default(), macos));
        assert!(!decision_chord(alt, macos));
    }
}
