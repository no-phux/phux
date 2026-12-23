//! Rows as text: how deep they may nest, and what a damaged one does.

use std::hash::{DefaultHasher, Hash, Hasher};

use phux_core::block::{
    Block, LayoutNode, MAX_LAYOUT_DEPTH, MAX_ROW_NESTING, Op, Tab, read_row, write_row,
};
use proptest::prelude::*;
use serde_json::{Value, json};

use crate::requests::{new_leaf, tab_of};
use crate::support::{block, leaf, row, tab};

/// A tab as deep as one may be, with its last leaf at the bottom.
fn deepest() -> Tab {
    let last = u8::try_from(MAX_LAYOUT_DEPTH).unwrap();
    let layout = (2..=last).fold(leaf(1), |inner, n| row(5000, leaf(n), inner));
    assert_eq!(layout.depth(), MAX_LAYOUT_DEPTH);
    tab(1, layout)
}

/// `levels` arrays, one inside the other.
fn nested(levels: usize) -> Value {
    (1..levels).fold(json!([]), |inner, _| json!([inner]))
}

#[test]
fn the_deepest_tab_and_its_unknown_fields_come_back() {
    let mut value = serde_json::to_value(deepest()).unwrap();
    let mut stack = &mut value["layout"];
    while stack.get("split").is_some() {
        stack = &mut stack["split"]["second"];
    }
    stack["leaf"]["later"] = json!({"deep": [1]});
    let text = value.to_string();
    assert!(
        serde_json::from_str::<Tab>(&text).is_err(),
        "why read_row exists"
    );
    let read: Tab = read_row(&text).unwrap();
    let written = write_row(&read).unwrap();
    assert_eq!(read_row::<Value>(&written).unwrap(), value);
}

#[test]
fn a_request_for_the_deepest_tab_fits_in_a_row() {
    let last = MAX_LAYOUT_DEPTH - 1;
    let layout = (0..last).fold(new_leaf(), |inner, _| {
        let beside = new_leaf();
        LayoutNode::split(
            phux_core::block::Axis::Row,
            crate::support::share(5000),
            beside,
            inner,
        )
    });
    let request = tab_of(layout);
    let text = write_row(&request).unwrap();
    assert_eq!(read_row::<Op>(&text).unwrap(), request);
}

#[test]
fn what_would_not_be_read_is_not_written() {
    // The row itself is one level.
    let mut row = block(1);
    let deep = nested(MAX_ROW_NESTING - 1);
    row.extra.insert("later".to_owned(), deep);
    let text = write_row(&row).unwrap();
    assert_eq!(read_row::<Block>(&text).unwrap(), row);
    let deeper = nested(MAX_ROW_NESTING);
    row.extra.insert("later".to_owned(), deeper);
    let refused = write_row(&row).unwrap_err().to_string();
    assert!(refused.contains("nests past 256 levels"), "{refused}");
    let text = serde_json::to_string(&row).unwrap();
    assert!(read_row::<Block>(&text).is_err());
}

#[test]
fn a_hostile_row_is_refused_before_it_costs_any_stack() {
    for text in ["[".repeat(4_000_000), r#"{"a":"#.repeat(1_000_000)] {
        let refused = read_row::<Value>(&text).unwrap_err().to_string();
        assert!(refused.contains("nests past"), "{refused}");
    }
}

#[test]
fn a_repeated_key_is_an_error_at_any_depth() {
    let text = write_row(&block(1)).unwrap();
    let repeats = [
        (r#""alias":"#, r#""alias":1,"alias":"#),
        (
            r#""placeable":true"#,
            r#""placeable":true,"placeable":false"#,
        ),
        (
            r#""principal":"owner""#,
            r#""principal":"owner","principal":"system""#,
        ),
        (r#""revision":"#, r#""later":1,"later":2,"revision":"#),
        (
            r#""revision":"#,
            r#""later":[{"a":1,"\u0061":2}],"revision":"#,
        ),
    ];
    for (once, twice) in repeats {
        let damaged = text.replacen(once, twice, 1);
        assert_ne!(damaged, text);
        let refused = read_row::<Block>(&damaged).unwrap_err().to_string();
        assert!(refused.contains("repeats"), "{refused}");
    }
}

#[test]
fn an_unknown_field_cannot_shadow_a_known_one() {
    let mut row = block(1);
    row.extra.insert("name".to_owned(), json!("other"));
    assert!(write_row(&row).is_err());
}

#[test]
fn text_after_a_row_is_an_error() {
    let text = write_row(&block(1)).unwrap();
    assert!(read_row::<Block>(&format!("{text} {{}}")).is_err());
}

/// The same JSON with the members of every object the other way round.
fn turned(value: &Value) -> String {
    match value {
        Value::Object(fields) => {
            let mut fields: Vec<_> = fields.iter().collect();
            fields.sort_by(|a, b| b.0.cmp(a.0));
            let member = |(k, v): (&String, &Value)| format!("{}:{}", json!(k), turned(v));
            let fields: Vec<_> = fields.into_iter().map(member).collect();
            format!("{{{}}}", fields.join(","))
        }
        Value::Array(items) => {
            let items: Vec<_> = items.iter().map(turned).collect();
            format!("[{}]", items.join(","))
        }
        plain => plain.to_string(),
    }
}

fn hash_of(value: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// `serde_json` keeps members sorted or as written, by a feature that any
/// crate in a build turns on for all. Run this with and without
/// `--features serde_json/preserve_order`.
#[test]
fn the_order_of_members_means_nothing() {
    let mut value = serde_json::to_value(block(1)).unwrap();
    let later = json!({"b": {"d": 1, "c": [{"f": 2, "e": 3}]}, "a": 4});
    value["later"] = later.clone();
    value["facts"]["later"] = later.clone();
    value["acts_for"] = json!({ "later": later });
    let (one, other) = (value.to_string(), turned(&value));
    assert_ne!(one, other);
    let row: Block = read_row(&one).unwrap();
    let same: Block = read_row(&other).unwrap();
    assert_eq!(row, same);
    assert_eq!(hash_of(&row.facts), hash_of(&same.facts));
    assert_eq!(hash_of(&row.acts_for), hash_of(&same.acts_for));
    let written = write_row(&same).unwrap();
    assert_eq!(read_row::<Block>(&written).unwrap(), row);

    // A retry is compared with the request in the receipt.
    let request = tab_of(new_leaf());
    let text = turned(&serde_json::to_value(&request).unwrap());
    assert_ne!(text, write_row(&request).unwrap());
    assert_eq!(read_row::<Op>(&text).unwrap(), request);
}

proptest! {
    #[test]
    fn an_unknown_fraction_does_not_move(
        fraction in prop_oneof![proptest::num::f64::NORMAL, 0.0..1.0_f64]
    ) {
        let mut row = block(1);
        row.extra.insert("later".to_owned(), json!(fraction));
        let text = write_row(&row).unwrap();
        let back = write_row(&read_row::<Block>(&text).unwrap()).unwrap();
        prop_assert_eq!(back, text);
    }
}
