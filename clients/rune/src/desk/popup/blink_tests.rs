//! Only the independent popup grid blinks; the ordinary panes do not.

use super::*;

fn popup(output: &str, reduced: bool) -> (Arc<Client>, rune::Runtime<Desk>) {
    let replica = crate::test_support::terminal::Replica::new(80, 24, 2);
    let client = replica.client.clone();
    client
        .feed(phux_wire_fixtures::output_on(
            &id(2),
            [2, 2],
            1,
            output.as_bytes(),
        ))
        .unwrap();
    let mut desk = replica.window();
    desk.connection.shown = Some(replica.shown());
    let mut rt = crate::test_support::app(desk, crate::test_support::SIZE, 1.0);
    rt.set_system_reduced_motion(reduced);
    rt.frame(0.0);
    let request = open(&mut rt, "popup blink fixture");
    rt.update(|desk, _| {
        assert!(desk.popup_spawned(&client, request, Some(&id(2)), None));
        desk.focused = true;
    });
    rt.frame(0.0);
    assert!(rt.presented("popup").is_some());
    assert_eq!(rt.state.keyboard().map(|(id, _)| id.clone()), Some(id(2)));
    assert!(rt.state.connection.others.is_empty());
    let underlying = client
        .acquire_view(rt.state.connection.shown.as_ref().unwrap().view.unwrap())
        .unwrap();
    assert_eq!(
        crate::grid::blink_phase(&underlying, true),
        crate::grid::blink_phase(&underlying, false)
    );
    (client, rt)
}

fn at(
    client: &Client,
    rt: &mut rune::Runtime<Desk>,
    clock: f64,
    focused: bool,
    status: Status,
) -> bool {
    let before = rt.state.generation;
    let mut redraw = false;
    rt.update(|desk, tx| {
        desk.clock = clock;
        desk.focused = focused;
        desk.connection.status = status;
        redraw = desk.blink(client, tx);
    });
    assert_eq!(redraw, rt.state.generation > before);
    redraw
}

#[test]
fn popup_only_sgr5_text_rebuilds_on_phase_focus_and_connection_changes() {
    for reduced in [false, true] {
        let (client, mut rt) = popup("\x1b[1 q\x1b[5mpopup\x1b[0m", reduced);
        at(&client, &mut rt, 0.1, true, Status::Attached);
        assert!(at(&client, &mut rt, 0.7, true, Status::Attached));
        assert!(!rt.state.blink_on);
        assert!(at(&client, &mut rt, 0.8, false, Status::Attached));
        assert!(rt.state.blink_on);
        assert!(!at(&client, &mut rt, 0.9, false, Status::Attached));
        assert!(at(&client, &mut rt, 1.9, true, Status::Attached));
        assert!(at(&client, &mut rt, 2.0, true, Status::Connecting));
        assert!(rt.state.blink_on);
        assert!(!at(&client, &mut rt, 2.5, true, Status::Connecting));
    }
}

#[test]
fn popup_caret_only_flips_never_rebuild_the_grid() {
    for reduced in [false, true] {
        let (client, mut rt) = popup("\x1b[1 qordinary popup", reduced);
        at(&client, &mut rt, 0.1, true, Status::Attached);
        assert!(!at(&client, &mut rt, 0.7, true, Status::Attached));
        assert!(!rt.state.blink_on);
        assert!(!at(&client, &mut rt, 0.8, false, Status::Attached));
        assert!(!at(&client, &mut rt, 1.9, true, Status::Attached));
        assert!(!at(&client, &mut rt, 2.0, true, Status::Connecting));
    }
}
