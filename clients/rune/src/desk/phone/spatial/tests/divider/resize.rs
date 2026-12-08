//! A divider in the hand resizes the programs a few times a second, so
//! their text reflows while the hand pauses, and lands the exact sizes the
//! moment it lets go: never one resize per frame of the drag, never
//! nothing until release.

use super::*;

/// The frames' worth of terminal resizes the client sent since last asked.
fn sent(client: &Client) -> usize {
    outbound(client)
        .into_iter()
        .filter(|frame| matches!(frame, FrameKind::ResizeTerminal { .. }))
        .count()
}

fn poll_at(rt: &mut rune::Runtime<Desk>, clock: f64) {
    rt.update(move |d, tx| {
        d.poll(clock, tx);
    });
}

#[test]
fn a_held_divider_resizes_the_programs_a_few_times_a_second() {
    let (client, mut rt) = fixture(false);
    rt.set_viewport((1280.0, 720.0), 2.0);
    settle_springs(&mut rt);
    poll_at(&mut rt, 2.0);
    rt.frame(TICK);
    let _ = outbound(&client);
    let (x, y) = rt.find("divider-[]").expect("the divider");
    rt.pointer_down(x, y);
    rt.frame(TICK);
    // A second's drag at 120 Hz, a point and a half a frame.
    let mut to = x;
    let mut frames_sending = 0;
    for frame in 1..=120_u16 {
        poll_at(&mut rt, 2.0 + f64::from(frame) / 120.0);
        to = x + 1.5 * f32::from(frame);
        rt.pointer_move(to, y);
        rt.frame(TICK);
        if sent(&client) > 0 {
            frames_sending += 1;
        }
    }
    assert!(rt.state.connection.divider.dragging());
    assert!(
        (1..=11).contains(&frames_sending),
        "{frames_sending} frames of the drag resized the programs"
    );
    rt.pointer_up(to, y);
    rt.frame(TICK);
    poll_at(&mut rt, 3.2);
    rt.frame(TICK);
    let desk = &rt.state;
    let metrics = desk.metrics();
    let mut checked = 0;
    for id in [id(1), id(2), id(3)] {
        let Some(area) = desk.pane_area(&id) else {
            continue;
        };
        assert_eq!(
            desk.last_fit(&id),
            Some(metrics.fit(area)),
            "{id} has the size it shows once the hand lets go"
        );
        checked += 1;
    }
    assert!(checked >= 2, "the panes either side were laid out");
}
