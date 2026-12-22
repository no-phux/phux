//! Declarations: which are refused, and how one from a newer creator reads.

use phux_core::block::{EndsWith, Facts};
use phux_protocol::kinds::Verb;
use phux_resource::creator::{Declaration, Effect, MethodTarget, Repeat};
use serde_json::{Value, json};

pub(crate) fn facts(controllable: bool) -> Value {
    serde_json::to_value(Facts {
        controllable,
        ends_with: EndsWith::Itself,
        ..Facts::UNSEEN
    })
    .unwrap()
}

/// A small declaration with one of everything.
pub(crate) fn declaration() -> Value {
    json!({
        "name": "acme.board",
        "version": "3",
        "contract": 1,
        "flavors": [{
            "name": "wide",
            "title": "A wide board",
            "options_format": "acme.board/1",
            "outputs": [{
                "name": "events",
                "delivery": "log",
                "formats": ["acme.event/1"],
                "watch": {"verbs": ["observe"]},
            }],
            "input": ["acme.stroke/1"],
            "size": "pixels",
            "facts": facts(true),
        }],
        "methods": [{
            "name": "wipe",
            "on": "block",
            "effect": "write",
            "need": {"verbs": ["signal"]},
            "timeout_ms": 1000,
        }],
        "events": [{"name": "wiped", "need": {"verbs": ["observe"]}}],
    })
}

#[test]
fn a_complete_declaration_reads_without_a_note() {
    let read = Declaration::read(&declaration()).unwrap();
    assert_eq!(read.notes, []);
    assert_eq!(read.declaration.flavors.len(), 1);
}

/// What one change to a good declaration gets it refused for.
#[test]
fn every_fault_is_named_where_it_is() {
    let cases: &[(&str, Value, &str)] = &[
        ("/contract", json!(2), "contract"),
        ("/requires", json!(["holograms"]), "requires"),
        ("/name", json!("acme"), ""),
        ("/flavors/0/other_names", json!(["wide"]), "flavors"),
        (
            "/flavors/0/facts",
            facts(false),
            "flavors.0.facts.controllable",
        ),
        (
            "/flavors/0/input",
            json!([]),
            "flavors.0.facts.controllable",
        ),
        (
            "/flavors/0/outputs/0/formats",
            json!([]),
            "flavors.0.outputs.0.formats",
        ),
        (
            "/flavors/0/outputs/0/watch/verbs",
            json!([]),
            "flavors.0.outputs.0.watch",
        ),
        (
            "/flavors/0/open_need",
            json!({"verbs": ["observe"]}),
            "flavors.0.open_need",
        ),
        (
            "/flavors/0/options_schema",
            json!("{"),
            "flavors.0.options_schema",
        ),
        ("/methods/0/need/verbs", json!([]), "methods.0.need"),
        ("/methods/0/effect", json!("read"), "methods.0.need"),
        ("/methods/0/timeout_ms", json!(0), "methods.0.timeout_ms"),
        (
            "/methods/0/timeout_ms",
            json!(600_001),
            "methods.0.timeout_ms",
        ),
        ("/events/0/need/verbs", json!([]), "events.0.need"),
    ];
    for (pointer, value, at) in cases {
        let mut json = declaration();
        let (parent, field) = pointer.rsplit_once('/').unwrap();
        json.pointer_mut(parent).unwrap()[field] = value.clone();
        let faults = Declaration::read(&json).unwrap_err();
        assert_eq!(faults.len(), 1, "{pointer}: {faults:?}");
        assert_eq!(faults[0].at, *at, "{pointer}");
    }
}

#[test]
fn a_name_declared_twice_is_refused() {
    for list in ["flavors", "methods", "events"] {
        let mut json = declaration();
        let first = json[list][0].clone();
        json[list].as_array_mut().unwrap().push(first);
        let faults = Declaration::read(&json).unwrap_err();
        assert_eq!(faults[0].at, list);
    }
}

/// The first field added after 2.0 must not break an older host.
#[test]
fn a_newer_declaration_keeps_everything_this_build_understands() {
    let mut json = declaration();
    json["shine"] = json!({"colors": 3});
    json["flavors"][0]["sound"] = json!("beep");
    let screen = json!({
        "name": "holo",
        "delivery": "beamed",
        "formats": ["x/1"],
        "watch": {"verbs": ["observe"]},
    });
    json["flavors"][0]["outputs"]
        .as_array_mut()
        .unwrap()
        .push(screen);
    json["methods"].as_array_mut().unwrap().push(json!({
        "name": "teleport",
        "on": "planet",
        "need": {"verbs": ["input"]},
        "timeout_ms": 5,
    }));
    let read = Declaration::read(&json).unwrap();
    assert_eq!(
        read.declaration,
        Declaration::read(&declaration()).unwrap().declaration
    );
    let notes: Vec<_> = read.notes.iter().map(|note| note.at.as_str()).collect();
    assert_eq!(
        notes,
        [
            "flavors.0.outputs.1",
            "methods.1",
            "flavors.0.sound",
            "shine"
        ]
    );
}

/// Leaving out an unknown permission would ask for less than was meant.
#[test]
fn a_method_with_an_unknown_permission_is_off_not_open() {
    let mut json = declaration();
    json["methods"][0]["need"]["verbs"] = json!(["observe", "launch-rockets"]);
    let read = Declaration::read(&json).unwrap();
    assert!(read.declaration.methods.is_empty());
    assert!(read.notes[0].why.contains("launch-rockets"));
    json["methods"][0]["need"] = json!({"verbs": ["input"], "class": "galaxy"});
    assert!(
        Declaration::read(&json)
            .unwrap()
            .declaration
            .methods
            .is_empty()
    );
}

#[test]
fn an_effect_that_is_missing_or_unknown_is_dangerous() {
    let mut json = declaration();
    for effect in [Value::Null, json!("tickle")] {
        json["methods"][0].as_object_mut().unwrap().remove("effect");
        if !effect.is_null() {
            json["methods"][0]["effect"] = effect;
        }
        let read = Declaration::read(&json).unwrap().declaration;
        assert_eq!(read.methods[0].effect, Effect::Dangerous);
        assert_eq!(read.methods[0].repeat, Repeat::Once);
    }
}

#[test]
fn opening_needs_the_permission_to_create_unless_it_says_more() {
    let mut json = declaration();
    let need = |json: &Value| {
        let read = Declaration::read(json).unwrap().declaration;
        read.flavors[0].open_need.clone()
    };
    assert!(need(&json).verbs.contains(Verb::Create));
    json["flavors"][0]["open_need"] = json!({"verbs": ["create"], "class": "display"});
    assert_eq!(need(&json).class.unwrap().name(), "display");
}

#[test]
fn what_is_not_a_read_needs_at_least_the_permission_to_type() {
    let read = Declaration::read(&declaration()).unwrap().declaration;
    let wipe = read.method(MethodTarget::Block, "wipe").unwrap();
    assert!(wipe.needs().contains(Verb::Input));
    assert!(wipe.needs().contains(Verb::Signal));
    assert!(read.method(MethodTarget::Creator, "wipe").is_none());
}
