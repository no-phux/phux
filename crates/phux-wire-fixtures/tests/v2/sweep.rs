//! A field or choice from a later build, at every place in every record of
//! every message: kept, or refused in so many words. Never lost in silence.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use phux_protocol::v2::{Declaration, Fault, Record, SessionView, Tell, TellResult, Written};
use phux_wire_fixtures::v2::{Sample, messages};
use serde::Serialize;
use serde_json::Value;

use crate::coverage::rooms;
use crate::support::{build, fields};
use crate::{future, schema};

/// Every record in `message`: the position of its field, and its value.
fn records(message: &Sample) -> Vec<(usize, Value)> {
    let known = schema::records();
    let spec = message.spec();
    let of = |id: u32| spec.fields.iter().find(|field| field.id == id).unwrap();
    let all = fields(&message.frame()).into_iter().enumerate();
    all.filter(|(_, (id, _))| known.contains_key(of(*id).ty))
        .map(|(at, (_, value))| (at, serde_json::from_slice(&value).unwrap()))
        .collect()
}

/// `message` with one record replaced.
fn with(message: &Sample, at: usize, record: &Value) -> bytes::Bytes {
    let mut all = fields(&message.frame());
    all[at].1 = serde_json::to_vec(record).unwrap();
    build(message.spec().byte, &all)
}

/// What a row can't hold half understood: which thing is meant, where it is,
/// or a choice the rules depend on. Section 9 of the plan lists these, and
/// only these, as closed.
const CLOSED: [&str; 13] = [
    "Axis",
    "BlockRef",
    "CloseTarget",
    "DataAt",
    "EndsWith",
    "Home",
    "Home.unmatched",
    "LayoutNode_Stack",
    "OnEnd",
    "Reach",
    "RunState",
    "SessionLifetime",
    "SessionOn",
];

/// What a request may hold unknown, because a row keeps it as it is: a field
/// of a split, and what kind of party a block acts for.
const KEPT_IN_REQUESTS: [&str; 3] = ["OutsideKind", "PrincipalId", "Split_NewStack"];

#[test]
fn nothing_a_later_build_adds_is_lost_in_silence() {
    let requests = ["Op", "Subscription", "DataAt", "Target", "Looked"];
    let (mut kept, mut refused) = ([0, 0], BTreeSet::new());
    let mut held = BTreeSet::new();
    for message in messages() {
        for (at, record) in records(&message) {
            let id = fields(&message.frame())[at].0;
            let spec = message.spec();
            let ty = spec.fields.iter().find(|field| field.id == id).unwrap().ty;
            let is_request = requests.contains(&ty);
            for room in rooms(ty, &record) {
                for later in future::at(&record, &room) {
                    let Ok(read) = message.try_read_like(&with(&message, at, &later)) else {
                        if !is_request {
                            refused.insert(room.name.clone());
                        }
                        continue;
                    };
                    let back = fields(&read.frame());
                    let back: Value = serde_json::from_slice(&back[at].1).unwrap();
                    assert_eq!(back, later, "{} at {}", spec.name, room.at);
                    kept[usize::from(is_request)] += 1;
                    if is_request {
                        held.insert(room.name.clone());
                    }
                }
            }
        }
    }
    assert!(kept[0] > 1000, "{kept:?}");
    let names = |all: &[&str]| all.iter().map(|name| (*name).to_owned()).collect();
    let closed: BTreeSet<String> = names(&CLOSED);
    assert!(refused.is_subset(&closed), "{refused:?}");
    let may: BTreeSet<String> = names(&KEPT_IN_REQUESTS);
    assert!(held.is_subset(&may), "{held:?}");
    assert!(held.contains("Split_NewStack"), "{held:?}");
}

/// The first message with a record called `name`, and which of its fields that is.
fn holder(name: &str) -> Option<(Sample, usize)> {
    let holds = |message: &Sample, id: u32| {
        let all = message.spec().fields;
        all.iter().any(|field| field.id == id && field.ty == name)
    };
    let mut all = messages().into_iter().filter_map(|message| {
        let all = fields(&message.frame());
        let at = all.iter().position(|(id, _)| holds(&message, *id));
        at.map(|at| (message, at))
    });
    all.next()
}

/// The samples of the messages hold one of each record. Here are all of
/// them, so that every choice has its turn.
#[test]
fn every_other_sample_keeps_what_a_later_build_adds() {
    let requests = [
        "Op",
        "Subscription",
        "DataAt",
        "Target",
        "Looked",
        "Tell",
        "TellResult",
    ];
    let mut refused = BTreeSet::new();
    for (name, samples) in phux_wire_fixtures::v2::records() {
        if requests.contains(&name) {
            continue;
        }
        let (message, at) = holder(name).unwrap_or_else(|| panic!("no message holds {name}"));
        let own = fields(&message.frame())[at].1.clone();
        let own: Value = serde_json::from_slice(&own).unwrap();
        for sample in samples.into_iter().filter(|sample| *sample != own) {
            for room in rooms(name, &sample) {
                for later in future::at(&sample, &room) {
                    let read = message.try_read_like(&with(&message, at, &later));
                    let Ok(read) = read else {
                        refused.insert(room.name.clone());
                        continue;
                    };
                    let back = fields(&read.frame());
                    let back: Value = serde_json::from_slice(&back[at].1).unwrap();
                    assert_eq!(back, later, "{name} at {}", room.at);
                }
            }
        }
    }
    assert!(
        refused.iter().all(|name| CLOSED.contains(&name.as_str())),
        "{refused:?}"
    );
    assert!(refused.len() > 8, "{refused:?}");
}

/// A run must end even when nobody here knows how.
#[test]
fn an_ending_nobody_knows_is_still_an_ending() {
    let later = serde_json::json!({"evaporated": {"at": 9}});
    for (name, record) in [
        ("BLOCK_ENDED", later.clone()),
        (
            "BLOCK_WITHDRAW",
            serde_json::json!({"ended": {"outcome": later}}),
        ),
    ] {
        let message = messages().into_iter().find(|m| m.name() == name).unwrap();
        let at = records(&message)[0].0;
        let read = message.read_like(&with(&message, at, &record));
        let back = fields(&read.frame())[at].1.clone();
        assert_eq!(serde_json::from_slice::<Value>(&back).unwrap(), record);
    }
}

/// What is written again of `record`, called `name`, or whether it is refused as new (`r`) or as damage (`d`).
fn outcome(name: &str, held: Option<&(Sample, usize)>, record: &Value) -> Result<String, char> {
    let read = match name {
        // Some are passed on unread, and some are in no message.
        "SessionView" => alone::<SessionView>(record),
        "Declaration" => alone::<Declaration>(record),
        "Tell" => alone::<Tell>(record),
        "TellResult" => alone::<TellResult>(record),
        _ => {
            let (message, at) = held.unwrap_or_else(|| panic!("no message holds {name}"));
            let read = message.try_read_like(&with(message, *at, record));
            let back = |read: Sample| fields(&read.frame()).swap_remove(*at).1;
            read.map(|read| String::from_utf8(back(read)).unwrap())
                .map_err(|error| error.fault)
        }
    };
    read.map_err(|fault| if fault.is_unknown() { 'r' } else { 'd' })
}

fn alone<T: Record + Serialize>(record: &Value) -> Result<String, Fault> {
    let read: T = Written::of_same(record)?.read()?;
    Ok(serde_json::to_string(&read).unwrap())
}

/// For whoever reads protocol 2 in another language: every sample as it is written, and under it each place where a
/// later build might add something, with what becomes of a field there, or of a choice without and with something in
/// it. `k` is kept, `r` refused as new.
#[test]
fn what_becomes_of_each_addition_is_recorded() {
    let mut text = String::new();
    for (name, samples) in phux_wire_fixtures::v2::records() {
        let held = holder(name);
        for sample in samples {
            let _ = writeln!(
                text,
                "{name}\n  {}",
                outcome(name, held.as_ref(), &sample).unwrap()
            );
            for room in rooms(name, &sample) {
                let all = future::at(&sample, &room);
                let all = all.iter().map(|later| {
                    outcome(name, held.as_ref(), later).map_or_else(|why| why, |_| 'k')
                });
                let _ = writeln!(text, "    {} {}", all.collect::<String>(), room.at);
            }
        }
    }
    assert!(text.contains(" kk ") && text.contains(" rr ") && !text.contains(" d"));
    schema::matches_file("tests/v2/records.txt", &text);
}
