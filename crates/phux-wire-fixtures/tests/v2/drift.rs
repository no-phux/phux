//! The wire's records are the ones core stores.
//!
//! The two crates don't know each other, so the types are written twice.
//! Here each is read as the other, and the names each was derived with are
//! compared, so a change to one alone fails.

use phux_core::block as core;
use phux_protocol::v2 as wire;
use phux_wire_fixtures::v2::{FAR, HOST, block, record, session};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::future;
use crate::probe::names;

/// Read `value` as `T`, which must understand every part of it.
fn understood<T: DeserializeOwned + Serialize + std::fmt::Debug>(value: &Value) {
    let read: T = serde_json::from_value(value.clone()).unwrap_or_else(|e| panic!("{e}: {value}"));
    assert_eq!(serde_json::to_value(&read).unwrap(), *value);
    let shown = format!("{read:?}");
    for unknown in ["Unknown(Object", "Unknown(String", "extra: {\""] {
        assert!(!shown.contains(unknown), "{unknown} in {shown}");
    }
}

/// Both read `value` the same way, whatever they make of it.
fn alike<C, W>(value: &Value)
where
    C: DeserializeOwned + Serialize,
    W: DeserializeOwned + Serialize,
{
    let core = serde_json::from_value::<C>(value.clone());
    let wire = serde_json::from_value::<W>(value.clone());
    match (core, wire) {
        (Ok(core), Ok(wire)) => {
            let core = serde_json::to_value(core).unwrap();
            assert_eq!(core, serde_json::to_value(wire).unwrap(), "{value}");
        }
        (Err(_), Err(_)) => {}
        (core, wire) => panic!("core {:?}, wire {:?}: {value}", core.err(), wire.err()),
    }
}

fn view() -> Value {
    record("SessionView").swap_remove(0)
}

fn host(name: &str) -> Vec<Value> {
    let view = record("HostView").swap_remove(0);
    view[name].as_array().unwrap().clone()
}

fn rows(name: &str) -> Vec<Value> {
    view()[name].as_array().unwrap().clone()
}

/// Every field and choice the wire has (the samples hold them all) is one
/// core has, and means the same.
#[test]
fn core_understands_everything_the_wire_can_say() {
    understood::<core::Session>(&view()["session"]);
    rows("tabs").iter().for_each(understood::<core::Tab>);
    rows("closes")
        .iter()
        .for_each(understood::<core::PendingClose>);
    host("owed").iter().for_each(understood::<core::Owed>);
    host("stops")
        .iter()
        .for_each(understood::<core::PendingStop>);
    for row in rows("blocks") {
        understood::<core::Block>(&row["block"]);
    }
    record("Op").iter().for_each(understood::<core::Op>);
    record("Attribution")
        .iter()
        .for_each(understood::<core::Attribution>);
    record("Outcome")
        .iter()
        .for_each(understood::<core::Outcome>);
    record("ProcIdentity")
        .iter()
        .for_each(understood::<phux_core::ProcIdentity>);
}

/// Requests a peer has no way to send. `RUN_*` reports have messages of
/// their own.
///
/// Whoever adds a request to core that only the server makes adds its name
/// here, as it is in JSON, in the same commit. One that a client may send
/// goes into `phux_protocol::v2::Op` instead, and so into the schema.
const NOT_ON_THE_WIRE: &[&str] = &[
    "close_expired",
    "owed_settled",
    "set_facts",
    "start_again",
    "hand_over",
    "run_started",
    "run_resumed",
    "run_ended",
    "run_lost",
    "run_saved",
    "withdraw",
    // Only for clients older than 2.0.
    "session_arrange",
    "session_await",
];

fn assert_same<C: DeserializeOwned, W: DeserializeOwned>(what: &str) {
    let core = names::<C>();
    assert_eq!(core, names::<W>(), "{what}");
    assert!(!core.is_empty(), "{what} says no names");
}

/// Every name core has is one the wire has.
#[test]
fn the_wire_has_every_name_core_has() {
    macro_rules! same {
        ($($name:ident),* $(,)?) => {$(
            assert_same::<core::$name, wire::$name>(stringify!($name));
        )*};
    }
    same!(
        ActsFor,
        Chosen,
        Claim,
        Role,
        Attribution,
        Axis,
        BlockRef,
        CloseTarget,
        Detached,
        EndsWith,
        Evidence,
        Facts,
        FlavorRef,
        Home,
        NewBlock,
        NewStack,
        NewTab,
        OnEnd,
        Outcome,
        OutsideKind,
        Party,
        PlaceAt,
        Reach,
        Run,
        RunState,
        Side,
        StartNow,
        Why,
    );
    assert_same::<phux_core::Attrs, wire::Attrs>("Attrs");
    assert_same::<phux_core::PrincipalId, wire::PrincipalId>("PrincipalId");
    assert_same::<phux_core::ProcIdentity, wire::ProcIdentity>("ProcIdentity");
    assert_same::<phux_core::SessionLifetime, wire::SessionLifetime>("SessionLifetime");
    assert_same::<phux_core::project_identity::SessionProject, wire::Repository>("Repository");
}

/// The wire's requests are core's, less those no peer may send.
#[test]
fn the_wire_has_every_request_a_peer_may_send() {
    let hidden = |name: &String| {
        let op = name.split('.').next().unwrap();
        !NOT_ON_THE_WIRE.contains(&op)
    };
    let mut ops = names::<core::Op>();
    let all = ops.len();
    ops.retain(hidden);
    assert_eq!(
        ops,
        names::<wire::Op>(),
        "core and the wire differ; a request only the server makes belongs in NOT_ON_THE_WIRE"
    );
    assert!(
        all > ops.len() + NOT_ON_THE_WIRE.len(),
        "core lost some of them"
    );
}

/// The rows that keep unknown fields do not list theirs, so each is written
/// out here: a new field does not compile until it is.
#[test]
fn the_wire_has_every_field_of_every_row() {
    let extra = core::Extra::new;
    let first: Vec<core::Block> = rows("blocks")
        .into_iter()
        .map(|row| serde_json::from_value(row["block"].clone()).unwrap())
        .collect();
    let core::Block {
        key,
        alias,
        session: owner,
        home,
        borrowed,
        facts,
        made_by,
        name,
        detached,
        bound_to,
        runs_in,
        started_by,
        chosen,
        acts_for,
        reach,
        created,
        on_end,
        run,
        external,
        needs,
        revision,
        extra: _,
    } = first[0].clone();
    understood::<wire::Block>(&json!(core::Block {
        key,
        alias,
        session: owner,
        home,
        borrowed,
        facts,
        made_by,
        name,
        detached,
        bound_to,
        runs_in,
        started_by,
        chosen,
        acts_for,
        reach,
        created,
        on_end,
        run,
        external,
        needs,
        revision,
        extra: extra(),
    }));
    has_every_other_field(&first[0]);
}

fn has_every_other_field(first: &core::Block) {
    let extra = core::Extra::new;
    let core::Block {
        key,
        session: owner,
        name,
        needs,
        revision,
        created,
        ..
    } = first.clone();
    let by = first.started_by.clone();
    let made_by = first.made_by.clone();
    let stopped = first.run.clone().unwrap();
    let layout = core::LayoutNode::Split(Box::new(core::Split {
        axis: core::Axis::Row,
        share: core::Share::HALF,
        first: core::LayoutNode::Leaf(key.into()),
        second: core::LayoutNode::Leaf(key.into()),
        extra: extra(),
    }));
    let tab = core::TabKey::from_bytes([1; 16]);
    understood::<wire::Tab>(&json!(core::Tab {
        key: tab,
        session: owner,
        name,
        locked: true,
        layout,
        needs: needs.clone(),
        revision,
        extra: extra(),
    }));
    understood::<wire::Session>(&json!(core::Session {
        key: owner,
        name: "work".to_owned(),
        lifetime: phux_core::SessionLifetime::Persistent,
        awaiting: true,
        tabs: vec![tab],
        view: 4,
        attrs: phux_core::Attrs::default().into(),
        created,
        needs,
        revision,
        extra: extra(),
    }));
    let close = phux_core::OperationId::from_bytes([1; 16]);
    understood::<wire::PendingClose>(&json!(core::PendingClose {
        close,
        by,
        target: core::CloseTarget::Tab(tab),
        asked: created,
        until: created,
        force: true,
        extra: extra(),
    }));
    understood::<wire::Owed>(&json!(core::Owed {
        host: core::HostKey::from_bytes(*HOST.as_bytes()),
        block: key,
        close,
        since: created,
        force: true,
        extra: extra(),
    }));
    understood::<wire::PendingStop>(&json!(core::PendingStop {
        block: key,
        creator: made_by.creator.clone(),
        run: stopped,
        ends_with: core::EndsWith::Itself,
        bound_to: Some(key),
        close,
        since: created,
        force: true,
        extra: extra(),
    }));
}

/// What a newer build added means the same to both: kept, or refused.
#[test]
fn both_treat_the_future_alike() {
    for row in rows("blocks") {
        future::each(&row["block"], alike::<core::Block, wire::Block>);
    }
    future::each(&view()["session"], alike::<core::Session, wire::Session>);
    for tab in rows("tabs") {
        future::each(&tab, alike::<core::Tab, wire::Tab>);
    }
    for close in rows("closes") {
        future::each(&close, alike::<core::PendingClose, wire::PendingClose>);
    }
    for row in host("owed") {
        future::each(&row, alike::<core::Owed, wire::Owed>);
    }
    for row in host("stops") {
        future::each(&row, alike::<core::PendingStop, wire::PendingStop>);
    }
    for who in record("Attribution") {
        future::each(&who, alike::<core::Attribution, wire::Attribution>);
    }
    for op in record("Op") {
        future::each(&op, alike::<core::Op, wire::Op>);
    }
}

#[test]
fn both_take_the_same_names_and_numbers() {
    let long = "a".repeat(300);
    let longest = format!("a.{}", "b".repeat(126));
    let texts = [
        "",
        "a",
        "a.b",
        "a.b.c",
        "a..b",
        "A.b",
        "a.B",
        "a.1b",
        "a-b.c-d",
        "a.b-",
        "-a.b",
        "a--b",
        "a b",
        "a_b",
        "server",
        "Server",
        "...",
        "a:b",
        "phux.x",
        "9",
        "é",
        &long,
        &long[..64],
        &long[..65],
        &long[..120],
        &long[..121],
        &long[..128],
        &long[..256],
        &long[..257],
        &longest,
    ];
    for text in texts {
        let text = json!(text);
        alike::<core::CreatorName, wire::CreatorName>(&text);
        alike::<core::FlavorName, wire::FlavorName>(&text);
        alike::<core::ExternalId, wire::ExternalId>(&text);
        alike::<core::PluginId, wire::PluginId>(&text);
    }
    for share in [0, 1, 5000, 9999, 10_000, 65_535, 65_536] {
        alike::<core::Share, wire::Share>(&json!(share));
    }
    let key = block(7).to_string();
    let keys = [
        key.clone(),
        key.to_uppercase(),
        key[1..].to_owned(),
        "7".repeat(26),
    ];
    for key in keys {
        alike::<core::BlockKey, wire::BlockKey>(&json!(key));
        alike::<core::HostKey, wire::HostKey>(&json!(key));
    }
    let keys = [block(1), block(2)];
    for front in [0, 1, 2] {
        for blocks in [&keys[..], &keys[..1], &[]] {
            let stack = json!({"blocks": blocks, "front": front});
            alike::<core::Stack, wire::Stack>(&stack);
        }
    }
    assert_eq!(core::MAX_LAYOUT_DEPTH, wire::MAX_LAYOUT_DEPTH);
    assert_eq!(core::MAX_BOUND_DEPTH, wire::MAX_BOUND_DEPTH);
    assert_eq!(core::MAX_OPTIONS_BYTES, wire::MAX_OPTIONS_BYTES);
    assert_eq!(core::MAX_SAVED_BYTES, wire::MAX_SAVED_BYTES);
    assert_eq!(core::MAX_ROW_NESTING, wire::MAX_NESTING);
    let old = json!({"placeable": true, "needs_binding": false, "can_be_bound_to": false,
        "can_run_again": false, "controllable": false, "ends_with": "server", "holds_server": false});
    alike::<core::Facts, wire::Facts>(&old);
    assert_eq!(json!(core::Facts::UNSEEN), json!(wire::Facts::UNSEEN));
    assert_ne!(FAR, HOST);
    assert_eq!(session(1).to_string(), block(1).to_string());
}

/// A list of plain values inside a kept one, which no record has today.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct Listed {
    items: Vec<Item>,
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct Item {
    a: u8,
}

/// A field can be kept beside another, but not beside one of a list. Both
/// refuse that instead of dropping it.
#[test]
fn both_refuse_what_they_can_not_keep() {
    let refused = |value: &Value| {
        alike::<core::Kept<Listed>, wire::Kept<Listed>>(value);
        serde_json::from_value::<wire::Kept<Listed>>(value.clone()).is_err()
    };
    assert!(!refused(&json!({"items": [{"a": 1}], "later": [1]})));
    assert!(refused(&json!({"items": [{"a": 1, "later": 1}]})));
}
