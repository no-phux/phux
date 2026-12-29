//! Declarations: which are refused, and how one from a newer creator reads.

use phux_core::block::{EndsWith, Facts};
use phux_protocol::kinds::Verb;
use phux_resource::creator::{Contribution, Declaration, Effect, Repeat};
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
            "methods": [{
                "name": "wipe",
                "effect": "write",
                "need": {"verbs": ["signal"]},
                "timeout_ms": 1000,
            }],
            "events": [{"name": "wiped", "need": {"verbs": ["observe"]}}],
            "size": "pixels",
            "facts": facts(true),
        }],
        "methods": [{
            "name": "count",
            "effect": "read",
            "need": {"verbs": ["inventory"]},
            "timeout_ms": 1000,
        }],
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
            "/flavors/0/input_need",
            json!({"verbs": ["observe"]}),
            "flavors.0.input_need",
        ),
        (
            "/flavors/0/options_schema",
            json!("{"),
            "flavors.0.options_schema",
        ),
        (
            "/flavors/0/methods/0/need/verbs",
            json!([]),
            "flavors.0.methods.0.need",
        ),
        (
            "/flavors/0/methods",
            json!([{
                "name": "wipe",
                "effect": "read",
                "drives": true,
                "need": {"verbs": ["input"]},
                "timeout_ms": 1000,
            }]),
            "flavors.0.methods.0.drives",
        ),
        (
            "/methods",
            json!([{
                "name": "wipe", "effect": "write", "on_session": true,
                "need": {"verbs": ["organize"]}, "timeout_ms": 1000,
            }]),
            "methods.0.on_session",
        ),
        (
            "/flavors/0/methods/0/timeout_ms",
            json!(0),
            "flavors.0.methods.0.timeout_ms",
        ),
        (
            "/flavors/0/methods/0/timeout_ms",
            json!(600_001),
            "flavors.0.methods.0.timeout_ms",
        ),
        (
            "/flavors/0/events/0/need/verbs",
            json!([]),
            "flavors.0.events.0.need",
        ),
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

/// A caller has to be allowed to arrange both blocks. A right to a class says
/// nothing of a block.
#[test]
fn a_call_ties_only_by_a_right_to_both_blocks() {
    let organize = json!({"verbs": ["organize"]});
    let of_a_class = json!({"verbs": ["organize"], "class": "window"});
    for (effect, need, other, may) in [
        ("write", &organize, &organize, true),
        ("write", &organize, &json!({"verbs": ["observe"]}), false),
        ("write", &organize, &of_a_class, false),
        ("write", &of_a_class, &organize, false),
        ("read", &organize, &organize, false),
    ] {
        let mut json = declaration();
        json["flavors"][0]["methods"] = json!([{
            "name": "wipe", "effect": effect, "need": need, "timeout_ms": 1000,
            "names": {"arg": "block", "need": other, "ties": true},
        }]);
        let faults = Declaration::read(&json).map_or_else(|faults| faults, |_| Vec::new());
        let at: Vec<_> = faults.iter().map(|fault| &*fault.at).collect();
        let expected: &[&str] = if may {
            &[]
        } else {
            &["flavors.0.methods.0.names.ties"]
        };
        assert_eq!(at, expected, "{effect} {need} {other}");
    }
}

#[test]
fn a_name_declared_twice_is_refused() {
    for list in [
        "/flavors",
        "/methods",
        "/flavors/0/methods",
        "/flavors/0/events",
    ] {
        let mut json = declaration();
        let all = json.pointer_mut(list).unwrap().as_array_mut().unwrap();
        all.push(all[0].clone());
        let faults = Declaration::read(&json).unwrap_err();
        assert_eq!(faults[0].at, list[1..].replace('/', "."));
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
        "effect": "read",
        "need": {"verbs": ["levitate"]},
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
    json["flavors"][0]["methods"][0]["need"]["verbs"] = json!(["observe", "launch-rockets"]);
    let read = Declaration::read(&json).unwrap();
    assert!(read.declaration.flavors[0].methods.is_empty());
    assert!(read.notes[0].why.contains("launch-rockets"));
    json["flavors"][0]["methods"][0]["need"] = json!({"verbs": ["input"], "class": "galaxy"});
    assert!(
        Declaration::read(&json).unwrap().declaration.flavors[0]
            .methods
            .is_empty()
    );
}

#[test]
fn an_effect_that_is_missing_or_unknown_is_dangerous() {
    let mut json = declaration();
    for effect in [Value::Null, json!("tickle")] {
        json["flavors"][0]["methods"][0]
            .as_object_mut()
            .unwrap()
            .remove("effect");
        if !effect.is_null() {
            json["flavors"][0]["methods"][0]["effect"] = effect;
        }
        let read = Declaration::read(&json).unwrap().declaration;
        assert_eq!(read.flavors[0].methods[0].effect, Effect::Dangerous);
        assert_eq!(read.flavors[0].methods[0].repeat, Repeat::Once);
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

/// So any client can list what can be talked to, without knowing a creator.
#[test]
fn a_flavor_that_can_be_told_things_says_that_it_converses() {
    let mut json = declaration();
    let tell = json!({
        "name": "phux.tell/1", "effect": "write", "timeout_ms": 5,
        "need": {"verbs": ["input"]},
    });
    let methods = json["flavors"][0]["methods"].as_array_mut().unwrap();
    methods.push(tell);
    let faults = Declaration::read(&json).unwrap_err();
    assert_eq!(faults[0].at, "flavors.0.facts.converses");
    json["flavors"][0]["facts"]["converses"] = json!(true);
    let read = Declaration::read(&json).unwrap().declaration;
    assert!(read.flavors[0].facts.converses);
}

#[test]
fn what_is_not_a_read_needs_at_least_the_permission_to_type() {
    let read = Declaration::read(&declaration()).unwrap().declaration;
    let wipe = read.flavors[0].method("wipe").unwrap();
    assert!(wipe.needs().contains(Verb::Input));
    assert!(wipe.needs().contains(Verb::Signal));
    assert!(read.method("wipe").is_none());
}

/// A click in a window and a click on a display have one name and two
/// permissions, and a folder may be driven beside a document that is not.
#[test]
fn each_flavor_has_methods_of_its_own() {
    let mut json = declaration();
    let click = |class: &str| {
        json!([{
            "name": "click", "effect": "write", "drives": true,
            "need": {"verbs": ["input"], "class": class}, "timeout_ms": 5,
        }])
    };
    let flavor = |name: &str, methods: Value, driven: bool| {
        let mut flavor = json["flavors"][0].clone();
        flavor["name"] = json!(name);
        flavor["input"] = json!([]);
        flavor["methods"] = methods;
        flavor["facts"] = facts(driven);
        flavor
    };
    json["flavors"] = json!([
        flavor("window", click("window"), true),
        flavor("display", click("display"), true),
        flavor("document", json!([]), false),
    ]);
    let read = Declaration::read(&json).unwrap();
    assert_eq!(read.notes, []);
    let class = |n: usize| {
        let click = read.declaration.flavors[n].method("click").unwrap();
        click.need.class.unwrap().name()
    };
    assert_eq!((class(0), class(1)), ("window", "display"));
    assert!(read.declaration.flavors[2].method("click").is_none());
}

/// What drives a part of a block drives that block, whose input it is. It may
/// ask for it as well.
#[test]
fn a_part_is_not_driven_itself() {
    let mut json = declaration();
    json["flavors"][0]["input"] = json!([]);
    json["flavors"][0]["methods"] = json!([{
        "name": "tell", "effect": "write", "drives": true,
        "need": {"verbs": ["input"]}, "timeout_ms": 5,
    }]);
    json["flavors"][0]["facts"] = facts(false);
    assert!(Declaration::read(&json).is_err());
    json["flavors"][0]["facts"]["placeable"] = json!(false);
    json["flavors"][0]["facts"]["needs_binding"] = json!(true);
    let read = Declaration::read(&json).unwrap().declaration;
    let part = &read.flavors[0];
    assert!(part.is_part() && part.may_ask() && !part.is_driven());
    json["flavors"][0]["facts"] = facts(true);
    let whole = Declaration::read(&json).unwrap().declaration;
    assert!(!whole.flavors[0].is_part() && whole.flavors[0].is_driven());
}

/// The only thing that drove it is left out, so it is not driven here. That
/// is no reason to refuse everything else.
#[test]
fn a_flavor_that_loses_its_only_driving_method_still_loads() {
    let mut json = declaration();
    json["flavors"][0]["input"] = json!([]);
    json["flavors"][0]["methods"] = json!([{
        "name": "gaze", "drives": true, "effect": "write",
        "need": {"verbs": ["look-at"]}, "timeout_ms": 5,
    }]);
    let read = Declaration::read(&json).unwrap();
    let flavor = &read.declaration.flavors[0];
    assert!(!flavor.facts.controllable && flavor.methods.is_empty());
    let notes: Vec<_> = read.notes.iter().map(|note| note.at.as_str()).collect();
    assert_eq!(notes, ["flavors.0.methods.0", "flavors.wide"]);
}

#[test]
fn a_plugins_flavor_stands_on_one_the_creator_declared() {
    let mut json = declaration();
    json["takes_flavors"] = json!(true);
    let read = |json: &Value| Declaration::read(json).unwrap().declaration;
    let good = json!({
        "from": "acme.extras", "name": "poster", "base": "wide", "title": "A poster",
        "options": {"format": "acme.board/1", "bytes": ""},
    });
    let add = |json: &Value, change: &Value| {
        let mut contribution = good.clone();
        let change = change.as_object().unwrap().clone();
        contribution.as_object_mut().unwrap().extend(change);
        let contribution: Contribution = serde_json::from_value(contribution).unwrap();
        read(json)
            .base_of(&contribution)
            .map(|base| base.name.to_string())
    };
    assert_eq!(add(&json, &json!({})).unwrap(), "wide");
    for change in [
        json!({"name": "wide"}),
        json!({"base": "narrow"}),
        json!({"options": {"format": "other/1", "bytes": ""}}),
    ] {
        add(&json, &change).expect_err(&change.to_string());
    }
    let mut only_announced = json.clone();
    only_announced["flavors"][0]["opens"] = json!(false);
    add(&only_announced, &json!({})).unwrap_err();
    json["takes_flavors"] = json!(false);
    add(&json, &json!({})).unwrap_err();
}
