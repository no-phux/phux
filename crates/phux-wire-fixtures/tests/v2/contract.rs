//! The creator contract's values are the ones the wire carries.
//!
//! `phux_resource::creator` writes them as a creator uses them, and the wire
//! as peers send them. Each is read as the other here, so a change to one
//! alone fails.

use std::collections::BTreeSet;

use phux_protocol::v2 as wire;
use phux_protocol::v2::MessageSpec;
use phux_resource::creator as contract;
use phux_wire_fixtures::v2::record;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::probe::names;

/// Both read every sample of `record` completely, and `C` has no field or
/// choice that no sample has.
fn same<C, W>(name: &str)
where
    C: DeserializeOwned + Serialize,
    W: DeserializeOwned + Serialize,
{
    let samples = record(name);
    for sample in &samples {
        let shown = sample.to_string();
        let core: C =
            serde_json::from_value(sample.clone()).unwrap_or_else(|e| panic!("{e}: {shown}"));
        assert_eq!(serde_json::to_value(core).unwrap(), *sample, "{name}");
        let wire: W = serde_json::from_value(sample.clone()).unwrap();
        assert_eq!(serde_json::to_value(wire).unwrap(), *sample, "{name}");
    }
    has_only::<C>(name, &samples);
}

/// Every name `C` was derived with is in `samples`.
fn has_only<C: DeserializeOwned>(name: &str, samples: &[Value]) {
    let mut seen = BTreeSet::new();
    for sample in samples {
        match sample {
            Value::String(word) => {
                seen.insert(word.clone());
            }
            Value::Object(fields) => {
                for (field, value) in fields {
                    seen.insert(field.clone());
                    let inside = value.as_object().into_iter().flatten();
                    seen.extend(inside.map(|(inner, _)| format!("{field}.{inner}")));
                }
            }
            other => panic!("{other}"),
        }
    }
    let mut all = names::<C>();
    all.retain(|name| !name.ends_with("(value)"));
    assert!(!all.is_empty(), "{name} says no names");
    let missing: Vec<_> = all.iter().filter(|one| !seen.contains(*one)).collect();
    assert!(missing.is_empty(), "the wire has no {name}.{missing:?}");
}

/// Everything at `path` in the samples of `record`, lists opened.
fn part(name: &str, path: &[&str]) -> Vec<Value> {
    let mut at = record(name);
    for step in path {
        let next = at.iter().filter_map(|value| value.get(step).cloned());
        at = next
            .flat_map(|value| match value {
                Value::Array(items) => items,
                one => vec![one],
            })
            .collect();
    }
    assert!(!at.is_empty(), "{name} {path:?}");
    at
}

#[test]
fn the_contract_and_the_wire_say_the_same() {
    same::<contract::Declaration, wire::Declaration>("Declaration");
    same::<contract::Announce, wire::creator::Announce>("Announce");
    same::<contract::Announced, wire::creator::Announced>("Announced");
    same::<phux_core::block::Withdrawn, wire::creator::Withdrawn>("Withdrawn");
    same::<contract::RunAnswer, wire::creator::RunAnswer>("RunAnswer");
    same::<contract::GoneWhy, wire::creator::GoneWhy>("GoneWhy");
    same::<contract::Contributed, wire::creator::Contributed>("Contributed");
    same::<phux_core::block::Claim, wire::creator::Claim>("CreatorClaim");
    same::<contract::StartSummary, wire::creator::StartSummary>("StartSummary");
    same::<contract::Status, wire::Status>("Status");
    same::<contract::Ask, wire::Ask>("Ask");
    same::<contract::Reply, wire::Reply>("Reply");
    same::<contract::Tell, wire::Tell>("Tell");
    same::<contract::TellResult, wire::TellResult>("TellResult");
}

#[test]
fn and_so_do_the_parts_inside() {
    let flavors = part("Declaration", &["flavors"]);
    has_only::<contract::Flavor>("Flavor", &flavors);
    let outputs = part("Declaration", &["flavors", "outputs"]);
    has_only::<contract::OutputSpec>("OutputSpec", &outputs);
    let deliveries = part("Declaration", &["flavors", "outputs", "delivery"]);
    has_only::<contract::Delivery>("Delivery", &deliveries);
    has_only::<contract::MethodSpec>("MethodSpec", &part("Declaration", &["flavors", "methods"]));
    has_only::<contract::EventSpec>("EventSpec", &part("Declaration", &["flavors", "events"]));
    has_only::<contract::Need>("Need", &part("Declaration", &["methods", "need"]));
    has_only::<phux_core::block::Role>("Role", &part("Announce", &["acts_for"]));
    has_only::<contract::Progress>("Progress", &part("Status", &["progress"]));
    has_only::<contract::Activity>("Activity", &part("Status", &["activity"]));
    has_only::<contract::AskForm>("AskForm", &part("Ask", &["form"]));
    has_only::<contract::AnswerBy>("AnswerBy", &part("Ask", &["answer_by"]));
    let runs = part("Standing", &["runs"]);
    has_only::<contract::OnRecord>("OnRecord", &runs);
    let mut limits = names::<contract::Limits>();
    // Only the text form has lines.
    limits.retain(|name| name != "line");
    assert_eq!(limits, names::<wire::creator::Limits>());
    let mut clears = names::<contract::Clear>();
    // What the contract reads a word it does not know as.
    clears.retain(|name| name != "unknown");
    assert_eq!(clears, names::<wire::creator::Clear>());
    let sizes = part("SessionView", &["blocks", "size", "size"]);
    let mut size = names::<contract::Size>();
    // On the wire it is beside the size, whose bytes older builds know.
    size.retain(|name| name != "scale");
    let fields = sizes.iter().filter_map(Value::as_object);
    let fields: BTreeSet<String> = fields.flat_map(|size| size.keys().cloned()).collect();
    assert!(size.iter().all(|name| fields.contains(name)), "{size:?}");
    assert_eq!(contract::CONTRACT, wire::CONTRACT);
    assert_eq!(contract::TELL, wire::TELL);
    assert_eq!(contract::TELL_FORMAT, wire::TELL);
    assert_eq!(contract::TOLD_FORMAT, wire::TOLD);
}

/// The message types `T` accepts, as its own error lists them.
fn types<T: DeserializeOwned>() -> Vec<String> {
    let about = json!({"type": "?", "block": "a".repeat(26), "run": 1, "generation": 1});
    let Err(error) = serde_json::from_value::<T>(about) else {
        panic!("? is a type")
    };
    let error = error.to_string();
    let names = error.split('`').skip(3).step_by(2);
    names.map(str::to_owned).collect()
}

/// Everything the contract can say has a message of the same name.
#[test]
fn every_message_of_the_contract_is_on_the_wire() {
    let named = |specs: &[MessageSpec], name: &str| specs.iter().any(|spec| spec.name == name);
    let mut from = types::<contract::FromCreator>();
    from.extend(types::<contract::Report>());
    let to = types::<contract::ToCreator>();
    assert!(from.len() > 20 && to.len() > 15, "{from:?} {to:?}");
    for name in from {
        assert!(
            named(wire::FromCreator::SPECS, &name.to_uppercase()),
            "{name}"
        );
    }
    for name in to {
        // A refused registration is an `ERROR`, and a message nobody knows is
        // answered the same for every client.
        if ["creator_refused", "unsupported"].contains(&name.as_str()) {
            continue;
        }
        assert!(
            named(wire::ToCreator::SPECS, &name.to_uppercase()),
            "{name}"
        );
    }
}
