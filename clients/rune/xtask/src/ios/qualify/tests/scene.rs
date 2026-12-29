//! The Liquid Glass and scene lifecycle receipts the app publishes.

use serde_json::{Value, json};

use super::super::reports::*;
use super::super::scene::HAND_PICTURES;
use super::flow::running;
use super::write;
use super::{CHALLENGE, lifecycle};

pub(super) fn glass() -> Value {
    let control = |id: &str| json!({"id": id, "label": id, "shown": true, "frame": [0.0, 0.0, 44.0, 44.0], "enabled": true});
    json!({"schema": 1, "tapped": "phone-back",
        "terminal": [control(TOP_BAR[0]), control(TOP_BAR[1])],
        "sessions": [control(DOCK), control(DONE)]})
}

#[test]
fn top_bar_then_sessions_dock_is_valid() {
    validate_glass(&glass(), false).unwrap();
}

#[test]
fn rejects_missing_covered_undersized_hidden_or_disabled_glass() {
    let mut cases: Vec<Edit> = vec![
        Box::new(|g| g["schema"] = json!(2)),
        Box::new(|g| g["tapped"] = json!("phone-more")),
        Box::new(|g| g["tapped"] = json!(null)),
        Box::new(|g| drop(g["terminal"].as_array_mut().unwrap().remove(1))),
        Box::new(|g| drop(g["sessions"].as_array_mut().unwrap().remove(0))),
        Box::new(|g| drop(g["sessions"].as_array_mut().unwrap().remove(1))),
        Box::new(|g| g["terminal"][0]["frame"][2] = json!(43.0)),
        Box::new(|g| g["sessions"][0]["frame"][3] = json!(10.0)),
        Box::new(|g| g["terminal"][1]["shown"] = json!(false)),
        Box::new(|g| g["terminal"][0]["label"] = json!("")),
        Box::new(|g| g["terminal"][0]["enabled"] = json!(false)),
        Box::new(|g| g["sessions"][0]["enabled"] = json!(false)),
        Box::new(|g| g["terminal"][0]["frame"] = json!([0, 0, 44])),
    ];
    cases.push(Box::new(|g| {
        let covered = g["terminal"][0].clone();
        g["sessions"].as_array_mut().unwrap().push(covered);
    }));
    for (index, case) in cases.iter().enumerate() {
        let mut value = glass();
        case(&mut value);
        assert!(validate_glass(&value, false).is_err(), "case {index}");
    }
}

type Edit = Box<dyn Fn(&mut Value)>;

fn scene(value: &Value) -> Scene {
    Scene::parse(value.to_string().as_bytes()).unwrap()
}

fn background() -> Value {
    json!({"schema": 1, "background_frames": 3, "foreground_marker": CHALLENGE})
}

#[test]
fn lifecycle_receipts_require_strict_schema_marker_and_positive_integer_frames() {
    validate_cycle(&scene(&background()), &scene(&lifecycle())).unwrap();
    for bad in [json!({"schema": 2}), json!([]), json!({"schema": "1"})] {
        let parsed = Scene::parse(bad.to_string().as_bytes());
        assert!(parsed.is_err() || parsed.unwrap().background_frames().is_err());
    }
    for frames in [
        json!(0),
        json!(-1),
        json!(1.5),
        json!("3"),
        json!(true),
        json!(null),
    ] {
        let mut value = background();
        value["background_frames"] = frames.clone();
        let parsed = Scene::parse(value.to_string().as_bytes());
        assert!(
            parsed.and_then(|s| s.background_frames()).is_err(),
            "{frames}"
        );
    }
    let lower = CHALLENGE.to_lowercase();
    for marker in [json!(lower), json!("NOT-A-UUID"), json!(7), json!(null)] {
        let mut value = background();
        value["foreground_marker"] = marker.clone();
        let parsed = Scene::parse(value.to_string().as_bytes());
        assert!(
            parsed.map_or(true, |s| s.foreground_marker().is_err()),
            "{marker}"
        );
    }
}

#[test]
fn lifecycle_baseline_must_match_the_fresh_background_receipt() {
    let background = scene(&background());
    let bad = [
        ("background_frames", json!(2)),
        ("resumed_frames", json!(3)),
        ("resumed_frames", json!(null)),
        ("marker_seen", json!(false)),
        ("marker_seen", json!(null)),
        (
            "foreground_marker",
            json!("BBBBBBBB-BBBB-4CCC-8DDD-EEEEEEEEEEEE"),
        ),
    ];
    for (field, value) in bad {
        let mut resumed = lifecycle();
        resumed[field] = value.clone();
        let resumed = Scene::parse(resumed.to_string().as_bytes());
        let result = resumed.and_then(|resumed| validate_cycle(&background, &resumed));
        assert!(result.is_err(), "{field}={value}");
    }
}

#[test]
fn over_protocol_2_the_bar_has_the_inbox_and_there_is_no_dock() {
    let mut two = glass();
    validate_glass(&two, true).unwrap_err();
    two["terminal"][1]["id"] = json!(TOP_BAR_TWO[1]);
    validate_glass(&two, true).unwrap_err();
    two["sessions"].as_array_mut().unwrap().remove(0);
    validate_glass(&two, true).unwrap();
    validate_glass(&two, false).unwrap_err();
}

/// Blood's view on the phone is through only with every picture, in order.
#[test]
fn the_phones_own_view_shows_every_picture_in_order() {
    let shows = |names: Vec<&'static str>| {
        let mut left = names.into_iter();
        let mut fixture = running(move |argv, documents| {
            let report = documents.join("hand.json");
            if argv[0] == "/bin/ps"
                && !report.exists()
                && let Some(name) = left.next()
            {
                let last = left.len() == 0;
                write(&report, &json!({"schema": 1, "shown": name, "last": last}));
            }
            None
        });
        let documents = fixture.documents();
        let passed = fixture.lane.hand(&documents, 42).is_ok();
        let last = format!("{}.png", HAND_PICTURES[HAND_PICTURES.len() - 1]);
        assert_eq!(passed, fixture.out(&last).exists());
        passed
    };
    assert!(shows(HAND_PICTURES.to_vec()));
    assert!(!shows(HAND_PICTURES[..3].to_vec()));
    assert!(!shows(HAND_PICTURES.iter().rev().copied().collect()));
}
