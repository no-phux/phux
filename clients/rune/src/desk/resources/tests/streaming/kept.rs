//! A picture already drawn stays on screen through a detach, veiled once
//! that lasts long enough to notice, until the reattach's next one lands.
//! Never the waiting words over a picture the person was just looking at.

use super::*;

fn veil(rt: &Runtime<Desk>) -> Option<f32> {
    let key = format!("document-stale-{}", id(1));
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key.as_str()) && !e.exiting)
        .map(|e| e.opacity)
}

#[test]
fn a_detach_keeps_the_last_picture_veiled_until_the_next_lands() {
    let (client, mut rt, wake, _) = live();
    publish(&client, 1, ResourceKind::PixelSurface, PNG);
    step(&mut rt);
    finish(&mut rt, &wake);
    let old = ready(&rt).expect("a first picture");

    rt.update(|d, _| assert!(d.document_detached(&id(1))));
    rt.frame(0.05);
    assert_eq!(ready(&rt), Some(old), "the last picture stays");
    assert!(rt.state.connection.resources.entries[&id(1)].surface_stale());
    assert!(
        !crate::ui::shows(&rt, "Waiting"),
        "no waiting words over it"
    );
    assert_eq!(veil(&rt), Some(0.0), "unveiled while short");
    rt.frame(0.5);
    rt.frame(0.5);
    assert!(veil(&rt).is_some_and(|o| o > 0.9), "then veiled");

    // The reattach's cut rides a new stream.
    publish_on(
        &client,
        1,
        StreamId::new(2).unwrap(),
        ResourceKind::PixelSurface,
        &stamped(PNG, 2),
    );
    step(&mut rt);
    finish(&mut rt, &wake);
    let next = ready(&rt).expect("the next picture");
    assert_ne!(next, old);
    assert!(!rt.state.connection.resources.entries[&id(1)].surface_stale());
    assert_eq!(veil(&rt), None, "the veil lifts with the new picture");
}

#[test]
fn a_detach_before_any_picture_waits_quietly_again() {
    let (_client, mut rt, _wake, _) = live();
    rt.update(|d, _| assert!(d.document_detached(&id(1))));
    rt.frame(0.05);
    assert!(matches!(
        rt.state.connection.resources.entries[&id(1)].body,
        Body::Pending
    ));
    assert!(!crate::ui::shows(&rt, "Decoding"));
}
