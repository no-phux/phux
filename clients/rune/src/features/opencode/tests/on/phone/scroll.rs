//! The phone timeline's real scroll contract: a live but still empty
//! timeline advertises `scroll-up` with no vertical travel, and pinned Rune
//! refuses that action; once the fixture messages overflow, the same key
//! accepts it.

use super::*;

fn timeline_scroll_key() -> String {
    format!("scroll-{NATIVE}")
}

#[test]
fn a_live_empty_timeline_advertises_scroll_up_that_rune_refuses() {
    let (_replica, mut rt, _writes, said) = phone_timeline();
    said.send(Incoming::Opened).expect("the live stream");
    settle(&mut rt);
    let key = timeline_scroll_key();
    let tree = rt.accessibility_json();
    let node = crate::ui::keyed(&tree, &key).expect("the timeline scroll region");
    assert_eq!(node["role"].as_str(), Some("scroll-view"), "{node}");
    let actions = node["actions"].as_array().expect("the advertised actions");
    assert!(
        actions.iter().any(|action| action == "scroll-up"),
        "pinned Rune advertises scroll-up on the empty live timeline: {node}"
    );
    let scroll = node["scroll"].as_array().expect("the scroll range");
    assert_eq!(scroll.len(), 3, "{node}");
    assert_eq!(
        scroll[2].as_f64(),
        Some(0.0),
        "a timeline with no messages has no vertical travel: {node}"
    );
    assert!(
        !crate::mobile::accessibility_action(&mut rt, &key, "scroll-up"),
        "Rune must refuse scroll-up with no vertical travel"
    );
}

#[test]
fn an_overflowing_timeline_accepts_scroll_up() {
    let (_replica, mut rt, _writes, said) = phone_timeline();
    said.send(Incoming::Opened).expect("the live stream");
    settle(&mut rt);
    transcript(&mut rt, &said);
    let key = timeline_scroll_key();
    let tree = rt.accessibility_json();
    let node = crate::ui::keyed(&tree, &key).expect("the timeline scroll region");
    assert_eq!(node["role"].as_str(), Some("scroll-view"), "{node}");
    let actions = node["actions"].as_array().expect("the advertised actions");
    assert!(
        actions.iter().any(|action| action == "scroll-up"),
        "the overflowing timeline advertises scroll-up: {node}"
    );
    let scroll = node["scroll"].as_array().expect("the scroll range");
    assert_eq!(scroll.len(), 3, "{node}");
    assert!(
        scroll[2].as_f64().is_some_and(|max| max > 0.0),
        "the fixture transcript must overflow the phone: {node}"
    );
    assert!(
        crate::mobile::accessibility_action(&mut rt, &key, "scroll-up"),
        "Rune must accept scroll-up with vertical travel"
    );
    settle(&mut rt);
}
