//! The sheets that rest on the bottom edge go the way the others do.
use super::*;

/// The sheets that rest on the bottom edge (Machines, rename)
/// lower on a swipe down from their header as their close does, never
/// from their field, and the opening press lands no input in the
/// terminal.
#[test]
fn bottom_sheets_lower_on_a_downward_swipe_as_their_close_does() {
    type Open = fn(&mut Desk);
    use crate::desk::phone::dismiss::Bottom;
    let (client, mut rt) = detailed();
    rt.set_system_reduced_motion(true);
    let opens: [(Bottom, Open); 2] = [
        (Bottom::Machines, |d| {
            // Never spawn an installed CLI in a unit test.
            d.machines.phux = None;
            d.toggle_machines();
        }),
        (Bottom::Rename, |d| {
            let key = phux_protocol::ids::SessionKey::new([1; 16]).unwrap();
            d.rename_session(key, "phux");
        }),
    ];
    for (at, (sheet, open)) in opens.into_iter().enumerate() {
        let at = at as f64 * 4.0;
        rt.update(|d, tx| {
            open(d);
            tx.instant();
        });
        settle_ticks(&mut rt);
        assert_eq!(rt.state.swipe_away(), Some(Away::Bottom(sheet)));
        // The grabber says it pulls down; its header is the handle.
        assert!(rt.find("phone-sheet-grabber").is_some());
        let panel = crate::ui::element(&rt, sheet.key()).rect;
        let header = [panel[0] + panel[2] / 3.0, panel[1] + 24.0];
        if sheet == Bottom::Rename {
            // Its field's drags edit: no swipe starts there.
            let field = centre(&rt, "rename-field");
            drag(&mut rt, field, [0.0, 200.0], at + 1.0);
            assert_eq!(rt.state.swipe_away(), Some(Away::Bottom(sheet)));
        }
        // Short of its point, 30% of its own height, it stays; past it, it
        // goes.
        drag(&mut rt, header, [0.0, panel[3] * 0.2], at + 2.0);
        assert_eq!(rt.state.swipe_away(), Some(Away::Bottom(sheet)));
        drag(&mut rt, header, [0.0, panel[3] * 0.4], at + 3.0);
        assert_eq!(rt.state.swipe_away(), None, "{sheet:?} lowered");
        assert_eq!(rt.state.modal(), None, "{sheet:?} closed");
    }
    no_terminal_input(&client);
}

/// An edited name, like a typed reply, is never swiped away: Cancel, which
/// discards it, is a decision. Back to the name it opened with, it lowers.
#[test]
fn an_edited_rename_stays_under_a_downward_swipe() {
    use crate::desk::phone::dismiss::Bottom;
    let (client, mut rt) = detailed();
    rt.set_system_reduced_motion(true);
    rt.update(|d, tx| {
        let key = phux_protocol::ids::SessionKey::new([1; 16]).unwrap();
        d.rename_session(key, "phux");
        tx.instant();
    });
    settle_ticks(&mut rt);
    rt.update(|d, _| d.connection.tabs.rename_field.replace_text("phux mobile"));
    settle_ticks(&mut rt);
    assert_eq!(rt.state.swipe_away(), None);
    let panel = crate::ui::element(&rt, Bottom::Rename.key()).rect;
    let header = [panel[0] + panel[2] / 3.0, panel[1] + 24.0];
    let down = [0.0, panel[3] * 0.6];
    drag(&mut rt, header, down, 1.0);
    assert!(rt.state.modal().is_some(), "the edited name stays");
    assert_eq!(rt.state.connection.tabs.rename_field.text, "phux mobile");
    rt.update(|d, _| d.connection.tabs.rename_field.replace_text("phux"));
    settle_ticks(&mut rt);
    assert_eq!(rt.state.swipe_away(), Some(Away::Bottom(Bottom::Rename)));
    drag(&mut rt, header, down, 2.0);
    assert_eq!(rt.state.modal(), None, "the restored name allows dismissal");
    no_terminal_input(&client);
}

/// A sheet's dim lifts with it under the finger, and comes back whole
/// when a let-go short springs the sheet home.
#[test]
fn a_bottom_sheets_scrim_lifts_with_its_swipe() {
    use crate::desk::phone::dismiss::Bottom;
    let (_, mut rt) = detailed();
    rt.update(|d, tx| {
        // Never spawn an installed CLI in a unit test.
        d.machines.phux = None;
        d.toggle_machines();
        tx.instant();
    });
    run_frames(&mut rt, 60);
    let dim = "machines-scrim-dim";
    let whole = crate::ui::element(&rt, dim).opacity;
    let panel = crate::ui::element(&rt, Bottom::Machines.key()).rect;
    let header = [panel[0] + panel[2] / 3.0, panel[1] + 24.0];
    // Short of the 30% that closes it.
    let step = panel[3] * 0.04;
    finger(&mut rt, Started, header, 1.0);
    for k in 1..=6_u8 {
        let at = [header[0], header[1] + step * f32::from(k)];
        finger(&mut rt, Moved, at, 1.0 + 0.05 * f64::from(k));
    }
    settle_ticks(&mut rt);
    let lifted = crate::ui::element(&rt, dim).opacity;
    assert!(lifted < whole * 0.95, "{lifted} lifts from {whole}");
    finger(&mut rt, Ended, [header[0], header[1] + step * 6.0], 2.0);
    run_frames(&mut rt, 90);
    let back = crate::ui::element(&rt, dim).opacity;
    assert!((back - whole).abs() < 0.01, "{back} is whole again");
    assert_eq!(rt.state.swipe_away(), Some(Away::Bottom(Bottom::Machines)));
}
