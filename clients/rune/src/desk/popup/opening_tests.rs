//! The popup holds one look from the frame it opens: the pane's card at
//! the grid's size, words only once the wait is long enough to notice,
//! then the grid fading in where the card stood, never popping.

use phux_client_runtime::control::Status;
use phux_protocol::ids::ResourceId;
use rune::Runtime;

use crate::desk::Desk;
use crate::test_support::terminal::Replica;
use crate::ui::delay::SHOW_AFTER;

fn play(rt: &mut Runtime<Desk>, seconds: f64) {
    crate::test_support::play(rt, seconds);
}

fn seen(rt: &Runtime<Desk>, key: &str) -> Option<f32> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .map(|e| e.opacity)
}

#[test]
fn the_box_opens_on_the_panes_card_and_its_grid_fades_in() {
    // Two terminals streamed: the second is the one the popup's spawn makes.
    let replica = Replica::new(80, 24, 2);
    let mut desk = replica.window();
    replica.show(&mut desk);
    desk.connection.status = Status::Attached;
    let mut rt = crate::test_support::app(desk, (1100.0, 720.0), 1.0);
    rt.frame(0.0);
    rt.update(|d, _| d.open_popup("lazygit"));
    play(&mut rt, SHOW_AFTER - 0.05);
    assert!(
        rt.find("popup-opening").is_some(),
        "the empty card, at once"
    );
    assert_eq!(seen(&rt, "popup-opening-words"), Some(0.0), "no words yet");
    let card = crate::ui::element(&rt, "popup-opening").rect;
    play(&mut rt, 0.5);
    assert!(
        seen(&rt, "popup-opening-words").is_some_and(|o| o > 0.9),
        "a slow start says so"
    );

    let request = rt.state.connection.popup.request.expect("a spawn is out");
    let popup = ResourceId::local(2);
    let client = replica.client.clone();
    rt.update(|d, _| assert!(d.popup_spawned(&client, request, Some(&popup), None)));
    assert!(rt.state.popup_ready(), "its replica has a frame");
    rt.frame(1.0 / 120.0);
    let key = crate::ui::element_keys::pane_card(&popup);
    let mut fade = Vec::new();
    for _ in 0..30 {
        fade.push(seen(&rt, &key).unwrap_or(0.0));
        rt.frame(1.0 / 120.0);
    }
    assert!(fade.windows(2).all(|w| w[1] >= w[0]), "fades up: {fade:?}");
    assert!(
        fade.iter().any(|o| *o > 0.0 && *o < 1.0),
        "fades in, never pops: {fade:?}"
    );
    play(&mut rt, 0.5);
    assert_eq!(seen(&rt, &key), Some(1.0));
    assert!(rt.find("popup-opening").is_none());
    let grid = crate::ui::element(&rt, &key).rect;
    for (was, is) in card.iter().zip(grid) {
        assert!(
            (was - is).abs() < 1.0,
            "the grid stands where the card stood: {card:?} {grid:?}"
        );
    }
}
