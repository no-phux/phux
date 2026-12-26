//! Every place in a request where something hidden could be named, found
//! from the types: the committed schema says what each field is. A new
//! request, or a new field in one, is in here without anyone adding it.

use std::collections::BTreeSet;

use phux_core::SessionKey;
use phux_core::block::{
    BlockKey, BlockRef, CloseTarget, Evidence, HostKey, NewBlock, Op, PlaceAt, Reach, Side,
};
use phux_protocol::v2 as wire;
use phux_protocol::v2::server::Failure;
use phux_server::edge2::{Asker, Meant, Viewer, resolve};
use serde_json::{Map, Value, json};

use crate::host::{Host, is_shared, new_block, numbered, session};

const SCHEMA: &str = include_str!("../../../../docs/spec/wire-schema-2.json");

/// The types that name something, each with what stands for the one a
/// place is tried with.
const NAMES: [&str; 5] = [
    "SessionKey",
    "TabKey",
    "BlockKey",
    "OperationId",
    "ExternalId",
];

fn tried(kind: &str) -> String {
    format!("?{kind}")
}

/// Builds the smallest values that have the shape of a type.
struct Shapes(Value);

/// A value with one place to try, and where that is.
type Place = (String, Value);

impl Shapes {
    fn named<'a>(&'a self, schema: &'a Value) -> Option<(&'a str, &'a Value)> {
        let name = schema["$ref"].as_str()?.rsplit('/').next()?;
        Some((name, &self.0[name]))
    }

    /// Every value of this shape with exactly one place to try.
    fn places(&self, schema: &Value, within: &[&str]) -> Vec<Place> {
        if let Some((name, of)) = self.named(schema) {
            if NAMES.contains(&name) {
                return vec![(String::new(), json!(tried(name)))];
            }
            // A tab can nest for ever. Twice shows both sides of a split.
            if within.iter().filter(|other| **other == name).count() > 1 {
                return Vec::new();
            }
            return self.places(of, &[within, &[name]].concat());
        }
        for either in ["oneOf", "anyOf"] {
            if let Some(choices) = schema[either].as_array() {
                let places = choices.iter().flat_map(|one| self.places(one, within));
                return places.collect();
            }
        }
        if let Some(fields) = schema["properties"].as_object() {
            let whole = self.object(schema);
            let mut out = Vec::new();
            for (name, field) in fields {
                for (path, value) in self.places(field, within) {
                    let mut whole = whole.clone();
                    whole.insert(name.clone(), value);
                    let dot = if path.is_empty() { "" } else { "." };
                    out.push((format!("{name}{dot}{path}"), Value::Object(whole)));
                }
            }
            return out;
        }
        if let Some(items) = schema["prefixItems"].as_array() {
            let whole: Vec<_> = items.iter().map(|item| self.smallest(item)).collect();
            let each = items.iter().enumerate();
            let places = each.flat_map(|(n, item)| {
                self.places(item, within).into_iter().map({
                    let whole = whole.clone();
                    move |(path, value)| {
                        let mut whole = whole.clone();
                        whole[n] = value;
                        (format!("{n}{path}"), json!(whole))
                    }
                })
            });
            return places.collect();
        }
        if schema["items"].is_object() {
            let places = self.places(&schema["items"], within).into_iter();
            return places.map(|(path, value)| (path, json!([value]))).collect();
        }
        Vec::new()
    }

    fn object(&self, schema: &Value) -> Map<String, Value> {
        let required = schema["required"].as_array().into_iter().flatten();
        let fields = required.map(|name| {
            let name = name.as_str().unwrap();
            (name.to_owned(), self.smallest(&schema["properties"][name]))
        });
        fields.collect()
    }

    /// The smallest value of this shape. A name in it is `!` and its type,
    /// for one the sender can see.
    fn smallest(&self, schema: &Value) -> Value {
        if let Some((name, of)) = self.named(schema) {
            return match name {
                "CreatorName" => json!("acme.board"),
                "FlavorName" => json!("wide"),
                "PluginId" => json!("acme.a"),
                "Share" => json!(5000),
                "NewStack" => {
                    let block = self.smallest(&json!({"$ref": "/NewBlock"}));
                    json!({"blocks": [block], "front": 0})
                }
                _ if NAMES.contains(&name) || name == "HostKey" => json!(format!("!{name}")),
                _ => self.smallest(of),
            };
        }
        if let Some(value) = schema.get("const") {
            return value.clone();
        }
        for either in ["oneOf", "anyOf"] {
            if let Some(choices) = schema[either].as_array() {
                return self.smallest(&choices[0]);
            }
        }
        match schema["type"].as_str() {
            Some("object") => Value::Object(self.object(schema)),
            Some("array") => {
                if let Some(items) = schema["prefixItems"].as_array() {
                    return items.iter().map(|item| self.smallest(item)).collect();
                }
                let least = schema["minItems"].as_u64().unwrap_or(0);
                (0..least)
                    .map(|_| self.smallest(&schema["items"]))
                    .collect()
            }
            Some("integer") => json!(1),
            Some("boolean") => json!(false),
            Some("string") => json!("n"),
            _ => Value::Null,
        }
    }
}

/// Every value that differs from the smallest `Op` in one place only.
fn all_places() -> Vec<Place> {
    let mut schema: Value = serde_json::from_str(SCHEMA).unwrap();
    let shapes = Shapes(schema["records"].take());
    let op = shapes.0["Op"].clone();
    let mut seen = BTreeSet::new();
    let mut places = shapes.places(&op, &["Op"]);
    places.retain(|(_, value)| seen.insert(value.to_string()));
    places
}

/// A host with a guest's own things beside hidden ones.
struct Ground {
    host: Host,
    hidden: SessionKey,
    /// What can stand in a place, by its type.
    mine: Vec<(&'static str, String)>,
    secret: Vec<(&'static str, String)>,
}

const fn close(target: CloseTarget, undo_for_ms: u32) -> Op {
    Op::Close {
        target,
        undo_for_ms,
        only_if_empty: false,
        force: false,
    }
}

/// Open a block its creator calls `external`.
fn with_id(host: &mut Host, session: SessionKey, external: &str, reach: Reach) -> BlockKey {
    let mut new = new_block(None, reach, None);
    new.external = Some(external.parse().unwrap());
    opened(host, session, new)
}

fn opened(host: &mut Host, session: SessionKey, new: NewBlock) -> BlockKey {
    let at = PlaceAt::NewTab {
        session,
        index: None,
        name: None,
    };
    let block = Box::new(new);
    let done = host
        .ask(Op::Open {
            block,
            at,
            on: None,
        })
        .unwrap();
    done.applied.reply.blocks[0].block
}

fn ground() -> Ground {
    let mut host = Host::new();
    let (hidden, blocks) = session(&mut host, "secret", &[Reach::OwnerOnly; 3]);
    let (on, mine) = session(&mut host, "mine", &[Reach::Granted; 3]);
    with_id(&mut host, hidden, "wall", Reach::OwnerOnly);
    let gone = with_id(&mut host, hidden, "gone", Reach::OwnerOnly);
    host.ask(close(CloseTarget::Block(gone), 0)).unwrap();
    let tab = |host: &Host, block| host.model.tab_of(block).unwrap().key.to_string();
    let rename = |block| Op::BlockRename {
        block,
        name: Some("x".to_owned()),
        apart: false,
    };
    let mut operation = |op| host.ask(op).unwrap().operation.to_string();
    let hidden_close = operation(close(CloseTarget::Block(blocks[1]), 5000));
    let hidden_rename = operation(rename(blocks[0]));
    let my_close = operation(close(CloseTarget::Block(mine[1]), 5000));
    let secret = vec![
        ("SessionKey", hidden.to_string()),
        ("TabKey", tab(&host, blocks[0])),
        ("BlockKey", blocks[0].to_string()),
        ("OperationId", hidden_close),
        ("OperationId", hidden_rename),
        ("ExternalId", "wall".to_owned()),
        ("ExternalId", "gone".to_owned()),
    ];
    let mine = vec![
        ("SessionKey", on.to_string()),
        ("TabKey", tab(&host, mine[0])),
        ("BlockKey", mine[0].to_string()),
        ("OperationId", my_close),
        ("ExternalId", "mine".to_owned()),
        ("HostKey", host.model.host().to_string()),
    ];
    Ground {
        host,
        hidden,
        mine,
        secret,
    }
}

/// The request a shape stands for, with `with` in the place to try.
fn whole(value: &Value, ground: &Ground, tries: &str, with: &str) -> wire::Op {
    let mut text = value.to_string();
    for (kind, mine) in &ground.mine {
        text = text.replace(&format!("\"!{kind}\""), &format!("\"{mine}\""));
    }
    let text = text.replace(&tried(tries), with);
    let mut value: Value = serde_json::from_str(&text).unwrap();
    digests(&mut value);
    serde_json::from_value(value).unwrap_or_else(|why| panic!("{why}: {text}"))
}

/// Put the digest of no bytes where a shape has another.
fn digests(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            if let Some(digest) = fields
                .get_mut("options_digest")
                .filter(|had| had.is_string())
            {
                *digest = json!(new_block(None, Reach::Granted, None))["options_digest"].take();
            }
            fields.values_mut().for_each(digests);
        }
        Value::Array(items) => items.iter_mut().for_each(digests),
        _ => {}
    }
}

#[test]
fn every_place_in_a_request_treats_hidden_as_absent() {
    let ground = ground();
    let hidden = ground.hidden;
    let not_it = |key: SessionKey| key != hidden;
    let guest = Viewer::only(&not_it, &is_shared);
    let places = all_places();
    let mut kinds = BTreeSet::new();
    for (path, value) in &places {
        let kind = NAMES
            .iter()
            .find(|kind| value.to_string().contains(&tried(kind)));
        let kind = *kind.unwrap();
        kinds.insert(kind);
        for (_, secret) in ground.secret.iter().filter(|(of, _)| *of == kind) {
            let nothing = if kind == "ExternalId" {
                "nobody".to_owned()
            } else {
                SessionKey::from_bytes([0xEE; 16]).to_string()
            };
            let [told, none] = [secret, &nothing].map(|with| {
                let op = whole(value, &ground, kind, with);
                let mut host = ground.host.clone();
                let operation = host.operation();
                let told = host.send(operation, &op, &guest, &|_, _| true);
                let no = told.expect_err(&format!("{path} with {secret}: {op:?}"));
                assert_eq!(host.model, ground.host.model, "{path}");
                no
            });
            assert_eq!(told.outcome, Failure::Refused);
            let reason = told.refusal.reason.as_str();
            let known = ["not_found", "not_allowed"].contains(&reason);
            // Whom it works for: an id there is a person's and no block's.
            assert!(known || path.ends_with("outside.id"), "{path}: {told:?}");
            let told = format!("{told:?}").replace(secret, &nothing);
            assert_eq!(told, format!("{none:?}"), "{path}");
        }
    }
    assert_eq!(kinds.len(), NAMES.len(), "{kinds:?}");
    // As of 2.0.0. Fewer, and the walk through the schema broke.
    assert!(places.len() >= 100, "{} {places:#?}", places.len());
    let ops: BTreeSet<_> = places
        .iter()
        .map(|(path, _)| path.split('.').next())
        .collect();
    assert!(ops.len() >= 24, "{} {ops:?}", ops.len());
}

/// People can guess what a creator calls its own.
#[test]
fn an_id_of_a_creator_finds_nothing_for_others() {
    let mut ground = ground();
    let guest = Viewer::only(&|_| true, &is_shared);
    let at = PlaceAt::NewTab {
        session: ground.host.model.intake(),
        index: None,
        name: None,
    };
    let shown = with_id(&mut ground.host, ground.hidden, "shown", Reach::Granted);
    assert!(ground.host.model.block(shown).is_some());
    let mut told = BTreeSet::new();
    for id in ["wall", "gone", "shown", "nobody"] {
        let mut new = new_block(None, Reach::Granted, None);
        new.external = Some(id.parse().unwrap());
        let block = Box::new(new);
        let op = Op::Open {
            block,
            at: at.clone(),
            on: None,
        };
        let op = serde_json::from_value(serde_json::to_value(op).unwrap()).unwrap();
        let operation = ground.host.operation();
        let no = ground.host.send(operation, &op, &guest, &|_, _| true);
        told.insert(format!("{:?}", no.unwrap_err()));
        // Who sees everything finds what there is.
        let operation = ground.host.operation();
        let owner = Viewer::owner();
        ground
            .host
            .send(operation, &op, &owner, &|_, _| true)
            .unwrap();
    }
    assert_eq!(told.len(), 1, "{told:?}");
    // So does its creator.
    let mut new = new_block(None, Reach::Granted, None);
    new.external = Some("wall".parse().unwrap());
    let block = Box::new(new);
    let op = Op::Open {
        block,
        at,
        on: None,
    };
    let op = serde_json::from_value(serde_json::to_value(op).unwrap()).unwrap();
    ground.host.registered = true;
    let operation = ground.host.operation();
    let mut send = |viewer| ground.host.send(operation, &op, viewer, &|_, _| true);
    send(&guest).unwrap();
}

#[test]
fn only_a_host_link_chooses_a_key() {
    let mut ground = ground();
    let far = HostKey::from_bytes([3; 16]);
    let guest = Viewer::only(&|_| true, &is_shared);
    let intake = ground.host.model.intake();
    let hidden = ground.secret[2].1.parse().unwrap();
    let mut open = |key, on, borrow, viewer: &Viewer<'_>, evidence| {
        let mut new = new_block(None, Reach::Granted, None);
        (new.key, new.borrow) = (Some(key), borrow);
        let at = PlaceAt::NewTab {
            session: intake,
            index: None,
            name: None,
        };
        let block = Box::new(new);
        let op = Op::Open { block, at, on };
        let op = serde_json::from_value(serde_json::to_value(op).unwrap()).unwrap();
        ground.host.sender = evidence;
        let operation = ground.host.operation();
        let told = ground.host.send(operation, &op, viewer, &|_, _| true);
        told.map(|_| ())
            .map_err(|no| (no.refusal.reason.clone(), no.message))
    };
    let free = |n: u32| BlockKey::from_bytes(numbered(7000 + n));
    let (person, link) = (Evidence::Issued, Evidence::Relayed { by: far });
    let refused = open(hidden, Some(far), false, &guest, person.clone());
    assert_eq!(refused.clone().unwrap_err().0, "not_allowed");
    for borrow in [false, true] {
        assert_eq!(
            open(free(1), Some(far), borrow, &guest, person.clone()),
            refused
        );
    }
    assert_eq!(
        open(hidden, Some(far), true, &guest, person.clone()),
        refused
    );
    let owner = Viewer::owner();
    assert_eq!(
        open(free(2), Some(far), false, &owner, person.clone()),
        refused
    );
    // The owner shows a block that has its key on its own host already.
    assert_eq!(open(free(3), Some(far), true, &owner, person), Ok(()));
    assert_eq!(open(free(4), None, false, &guest, link), Ok(()));
}

/// Whatever is hidden from an agent, it can open beside itself.
#[test]
fn a_block_that_asks_knows_of_itself() {
    let mut host = Host::new();
    let (on, blocks) = session(&mut host, "mine", &[Reach::OwnerOnly, Reach::Granted]);
    let own = BlockRef {
        host: host.model.host(),
        block: blocks[0],
    };
    let guest = Viewer::only(&|_| true, &is_shared);
    let asker = Asker {
        block: Some(own),
        viewer: &guest,
        here: "studio",
    };
    let meant = resolve("self", None, &asker, &host.model).unwrap();
    assert!(matches!(meant, Meant::Blocks(found) if found.blocks.len() == 1));
    let at = PlaceAt::Beside {
        block: own.block,
        side: Side::Right,
        share: None,
    };
    let block = Box::new(new_block(None, Reach::Granted, None));
    let op = Op::Open {
        block,
        at,
        on: None,
    };
    let op = serde_json::from_value(serde_json::to_value(op).unwrap()).unwrap();
    let operation = host.operation();
    let told = host.send(operation, &op, &guest, &|_, _| true).unwrap_err();
    assert_eq!(told.refusal.reason, "not_found");
    host.asks = Some(own.block);
    let operation = host.operation();
    host.send(operation, &op, &guest, &|_, _| true).unwrap();
    // It reads of itself too, and of nothing else that is hidden.
    let other = host.ask(Op::SetReach {
        block: blocks[1],
        reach: Reach::OwnerOnly,
    });
    other.unwrap();
    let count = |viewer: &Viewer<'_>| {
        let view = host.reads(on, viewer).unwrap();
        view.blocks.len()
    };
    let itself = guest.asking_as(Some(own), &host.model);
    assert_eq!((count(&guest), count(&itself)), (1, 2));
    let elsewhere = BlockRef {
        host: HostKey::from_bytes([9; 16]),
        ..own
    };
    assert_eq!(count(&guest.asking_as(Some(elsewhere), &host.model)), 1);
}
