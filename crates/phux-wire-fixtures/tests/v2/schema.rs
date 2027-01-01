//! `docs/spec/wire-schema-2.json` is what the code declares, and every
//! message and field really behaves as it says.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::OnceLock;

use phux_protocol::ids::StreamId;
use phux_protocol::v2::creator::{
    Announce, Announced, Claim, Contributed, CutWhy, GoneWhy, InputVerdict, RunAnswer, Standing,
    StartSummary, Withdrawn,
};
use phux_protocol::v2::{
    Act, Applied, Ask, Attribution, ByteSpec, CreatorList, DataAt, Declaration, DeliveryKind,
    EndWhy, Event, Failure, FlavorList, Hold, HostView, Looked, Matches, MessageSpec, Op, Outcome,
    ProcIdentity, Record, Refusal, Reply, SessionView, Status, Subscription, TYPES, Target, Tell,
    TellResult, Verdict,
};
use phux_protocol::wire::frame::{DetachReason, ErrorCode, FrameKind};
use phux_wire_fixtures::v2::messages;
use schemars::SchemaGenerator;
use schemars::generate::SchemaSettings;
use serde_json::{Map, Value, json};

use crate::formats;
use crate::support::{SETS, build, fields};

const BYTES: [ByteSpec; 8] = [
    Act::SPEC,
    Hold::SPEC,
    Verdict::SPEC,
    DeliveryKind::SPEC,
    EndWhy::SPEC,
    Failure::SPEC,
    InputVerdict::SPEC,
    CutWhy::SPEC,
];

/// Call `$with` with every record there is.
macro_rules! each_record {
    ($with:ident) => {
        $with!(
            Contributed,
            GoneWhy,
            RunAnswer,
            Op,
            Subscription,
            DataAt,
            Target,
            Attribution,
            Declaration,
            ProcIdentity,
            Outcome,
            Status,
            Ask,
            Tell,
            TellResult,
            Refusal,
            Applied,
            HostView,
            SessionView,
            Looked,
            Matches,
            FlavorList,
            CreatorList,
            Event,
            Claim,
            Announce,
            Announced,
            Withdrawn,
            Standing,
            StartSummary,
            Reply
        )
    };
}

fn add<T: Record>(all: &mut SchemaGenerator) {
    let schema = all.subschema_for::<T>();
    assert_eq!(schema.as_value()["$ref"], format!("#/$defs/{}", T::NAME));
}

/// Every record's JSON Schema, those only found inside others included.
pub fn records() -> &'static Map<String, Value> {
    static ALL: OnceLock<Map<String, Value>> = OnceLock::new();
    ALL.get_or_init(generate)
}

/// What is read, with what a writer has to know beside it.
fn generate() -> Map<String, Value> {
    let mut read = json!(definitions(SchemaGenerator::default()));
    let written = SchemaSettings::default().for_serialize().into_generator();
    say_how_written(&mut read, &json!(definitions(written)));
    let Value::Object(read) = read else {
        unreachable!("it was made of a map")
    };
    read
}

fn definitions(mut all: SchemaGenerator) -> Map<String, Value> {
    macro_rules! add {
        ($($record:ty),* $(,)?) => {$( add::<$record>(&mut all); )*};
    }
    each_record!(add);
    all.take_definitions(true)
}

/// Add the order that the fields of each object are written in, and which of
/// them are left out while they say nothing: an absent one, or its default.
fn say_how_written(read: &mut Value, written: &Value) {
    match (&mut *read, written) {
        (Value::Object(read), Value::Object(written)) => {
            for (name, read) in read.iter_mut() {
                if let Some(written) = written.get(name) {
                    say_how_written(read, written);
                }
            }
        }
        (Value::Array(read), Value::Array(written)) => {
            let both = read.iter_mut().zip(written);
            both.for_each(|(read, written)| say_how_written(read, written));
        }
        _ => {}
    }
    let Some(Value::Object(fields)) = read.get("properties") else {
        return;
    };
    let order: Vec<_> = fields.keys().cloned().collect();
    let always = written["required"].as_array();
    let is_always = |name: &String| always.is_some_and(|all| all.contains(&json!(name)));
    let skipped: Vec<_> = order.iter().filter(|name| !is_always(name)).collect();
    let skipped = json!(skipped);
    if skipped != json!([]) {
        read["x-left-out"] = skipped;
    }
    if order.len() > 1 {
        read["x-order"] = json!(order);
    }
}

/// Most bytes the record called `name` may have; 0 when it is not one.
pub fn limit_of(name: &str) -> usize {
    macro_rules! limits {
        ($($record:ty),* $(,)?) => { [$((<$record as Record>::NAME, <$record as Record>::MAX_BYTES)),*] };
    }
    let all = each_record!(limits);
    all.iter()
        .find(|(record, _)| *record == name)
        .map_or(0, |found| found.1)
}

fn message(from: &str, spec: &MessageSpec) -> Value {
    let fields = spec.fields.iter().map(|field| {
        json!({
            "id": field.id, "name": field.name, "type": field.ty, "rust": field.rust,
            "required": field.required, "doc": field.doc.trim(),
        })
    });
    let mut row = json!({
        "name": spec.name, "rust": spec.rust, "type_byte": format!("{:#04x}", spec.byte), "from": from,
        "doc": spec.doc.trim(), "fields": fields.collect::<Vec<_>>(),
    });
    if !spec.answer.is_empty() {
        row["answer"] = json!(spec.answer);
    }
    row
}

/// Every record that asks for something.
fn requests() -> Vec<&'static str> {
    macro_rules! requests {
        ($($record:ty),* $(,)?) => { [$((<$record as Record>::NAME, <$record as Record>::IS_REQUEST)),*] };
    }
    let all = each_record!(requests).into_iter();
    all.filter_map(|(name, is)| is.then_some(name)).collect()
}

/// Every number that has a name, by that name.
fn named<T: std::fmt::Debug>(
    all: std::ops::RangeInclusive<u16>,
    read: impl Fn(u16) -> Option<T>,
) -> Value {
    let all = all.filter_map(|n| Some((format!("{:?}", read(n)?), json!(n))));
    Value::Object(all.collect())
}

fn schema() -> Value {
    let mut all: Vec<_> = SETS
        .iter()
        .flat_map(|(from, specs)| {
            specs
                .iter()
                .map(move |spec| (spec.byte, message(from, spec)))
        })
        .collect();
    all.sort_by_key(|(byte, _)| *byte);
    let choices = BYTES.iter().map(|spec| {
        let choices = spec
            .choices
            .iter()
            .map(|(name, byte, doc)| json!({ "name": name, "byte": byte, "doc": doc.trim() }));
        (spec.name.to_owned(), json!(choices.collect::<Vec<_>>()))
    });
    let records = records();
    let limits = records.keys().map(|name| (name.clone(), limit_of(name)));
    let limits = limits.filter(|(_, limit)| *limit > 0);
    let limits: Map<_, _> = limits.map(|(name, limit)| (name, json!(limit))).collect();
    json!({
        "description": [
            "Protocol 2.0, unfinished: no released phux speaks it. docs/spec/wire-schema.json is the protocol in use.",
            "Generated from crates/phux-protocol/src/v2 by `PHUX_UPDATE_WIRE_SCHEMA=1 cargo test -p phux-wire-fixtures --test v2 schema`. A test fails when the two differ.",
            "A frame is `length: u32 || type byte || fields`. A field is `id: varint || 4 || length: varint || value`, in any order. A field a reader does not know is skipped. All numbers are big-endian.",
            "`types` says how each value is written, `choices` lists the one-byte ones, and `records` holds the JSON Schema of the rest. A record keeps fields and choices its reader does not know; a request (one of `requests`) that holds one is refused, unless it is in a part that is stored as it is: a split, or whom a block acts for. `record_limits` is the most bytes each may have as text.",
            "`rust` is what the Rust code calls a message, or holds a field in. `x-order` is how the fields of a record are written, and `x-left-out` names those that are not written while they are absent or have their default. What is `x-open` may be a choice nobody knows, and what is `x-kept` keeps fields nobody knows.",
            "The first five fields of HELLO, all of PING, PONG, DETACH and DETACHED, and the first three of ERROR are what 1.x sends.",
            "`formats` are bytes that this protocol only carries: the ones a client of a terminal reads and writes. A creator may have others."
        ],
        "version": "2.0.0",
        "formats": formats::schema(),
        "types": TYPES.iter().map(|(name, doc)| ((*name).to_owned(), json!(doc))).collect::<Map<_, _>>(),
        "choices": choices.collect::<Map<_, _>>(),
        "messages": all.into_iter().map(|(_, row)| row).collect::<Vec<_>>(),
        "record_limits": limits,
        "requests": requests(),
        "error_codes": named(0..=u16::MAX, ErrorCode::from_wire),
        "detach_reasons": named(0..=255, |n| DetachReason::from_wire(u8::try_from(n).ok()?)),
        "records": records,
    })
}

/// `value` with every object's members in order of their names. Another crate
/// in the same build can make `serde_json` keep them as they came.
fn sorted(value: Value) -> Value {
    match value {
        Value::Object(members) => {
            let all: BTreeMap<_, _> = members.into_iter().collect();
            let all = all.into_iter().map(|(name, value)| (name, sorted(value)));
            Value::Object(all.collect())
        }
        Value::Array(items) => Value::Array(items.into_iter().map(sorted).collect()),
        other => other,
    }
}

/// Compare `text` with a file, or write it when asked to.
pub fn matches_file(path: &str, text: &str) {
    let root = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let path = root.join(path);
    if std::env::var_os("PHUX_UPDATE_WIRE_SCHEMA").is_some() {
        std::fs::write(&path, text).unwrap();
    }
    let committed = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        committed == text,
        "{} is out of date; run this test with PHUX_UPDATE_WIRE_SCHEMA=1",
        path.display()
    );
}

#[test]
fn the_committed_schema_is_what_the_code_declares() {
    let text = serde_json::to_string_pretty(&sorted(schema())).unwrap() + "\n";
    matches_file("../../docs/spec/wire-schema-2.json", &text);
}

/// The exact bytes of every message with every field set, then of what a
/// client of a terminal writes.
#[test]
fn every_message_keeps_its_exact_bytes() {
    let mut text = String::new();
    for sample in messages() {
        let _ = writeln!(text, "{}", sample.name());
        for (id, value) in fields(&sample.frame()) {
            let shown = match std::str::from_utf8(&value) {
                Ok(json) if json.starts_with(['{', '"']) => json.to_owned(),
                _ => value.iter().fold(String::new(), |mut hex, byte| {
                    let _ = write!(hex, "{byte:02x}");
                    hex
                }),
            };
            let _ = writeln!(text, "  {id} {shown}");
        }
    }
    text += &formats::vectors();
    matches_file("tests/v2/frames.txt", &text);
}

#[test]
fn every_message_and_field_is_in_the_schema() {
    let records = records();
    let mut sampled = BTreeMap::new();
    for sample in messages() {
        let frame = sample.frame();
        assert_eq!(sample.read_like(&frame), sample);
        let ids: Vec<_> = fields(&frame).iter().map(|(id, _)| *id).collect();
        assert!(sampled.insert(frame[4], ids).is_none(), "{}", sample.name());
    }
    for (_, specs) in SETS {
        for spec in specs {
            let ids = sampled.remove(&spec.byte);
            let ids = ids.unwrap_or_else(|| panic!("{} has no sample", spec.name));
            let declared: Vec<_> = spec.fields.iter().map(|field| field.id).collect();
            assert_eq!(ids, declared, "{}", spec.name);
            assert!(!spec.doc.trim().is_empty(), "{}", spec.name);
            for field in spec.fields {
                let known = TYPES.iter().any(|(name, _)| *name == field.ty)
                    || BYTES.iter().any(|spec| spec.name == field.ty)
                    || records.contains_key(field.ty);
                assert!(known, "{}.{}: {}", spec.name, field.name, field.ty);
                assert!(!field.doc.trim().is_empty(), "{}.{}", spec.name, field.name);
            }
        }
    }
    assert!(sampled.is_empty(), "{sampled:?}");
}

/// Leave out each field in turn: only a required one is missed.
#[test]
fn a_message_without_a_required_field_is_refused() {
    for sample in messages() {
        let whole = sample.frame();
        let specs = SETS.iter().flat_map(|(_, specs)| specs.iter());
        let spec = specs.clone().find(|spec| spec.byte == whole[4]).unwrap();
        for field in spec.fields {
            let mut rest = fields(&whole);
            rest.retain(|(id, _)| *id != field.id);
            let frame = build(whole[4], &rest);
            let refused = std::panic::catch_unwind(|| sample.read_like(&frame)).is_err();
            assert_eq!(refused, field.required, "{}.{}", spec.name, field.name);
        }
    }
}

/// The greeting is all 2.0 shares with 1.x. A byte 1.x has given a meaning
/// can't get another one, now or while both are worked on.
#[test]
fn no_message_takes_a_byte_that_1x_uses() {
    const SHARED: [&str; 7] = [
        "HELLO", "HELLO_OK", "PING", "PONG", "DETACH", "DETACHED", "ERROR",
    ];
    let mut bytes = BTreeSet::new();
    for (from, specs) in SETS {
        for spec in specs {
            assert!(bytes.insert(spec.byte), "{} is used twice", spec.byte);
            assert_eq!(
                spec.byte >= 0x80,
                from.starts_with("server"),
                "{}",
                spec.name
            );
            let empty = [0, 0, 0, 1, spec.byte];
            let old = FrameKind::decode(&empty);
            let free = matches!(
                old,
                Err(phux_protocol::wire::DecodeError::UnknownFrameKind { .. })
            );
            assert_eq!(!free, SHARED.contains(&spec.name), "{}: {old:?}", spec.name);
        }
    }
    // Retired by 1.x, and never to be used again.
    for retired in [0x15, 0x40, 0x91] {
        assert!(!bytes.contains(&retired));
    }
}

/// A hub routes by these ids without knowing the message.
#[test]
fn the_shared_field_ids_mean_one_thing() {
    let shared = [
        (1, "request_id"),
        (2, "stream"),
        (3, "caller"),
        (15, "asked_by"),
    ];
    let creators = [(4, "generation"), (5, "block"), (6, "run")];
    for (from, specs) in SETS {
        for spec in specs.iter().filter(|spec| !is_greeting(spec.name)) {
            let mut ids = BTreeSet::new();
            for field in spec.fields {
                assert!(
                    ids.insert(field.id),
                    "{}.{} is used twice",
                    spec.name,
                    field.id
                );
                let creator = from.contains("creator");
                if spec.name == "ERROR" && field.id > 1 {
                    continue;
                }
                let own = creators.iter().filter(|_| creator);
                for (id, name) in shared.iter().chain(own) {
                    let same = (field.id == *id) == (field.name == *name);
                    assert!(same, "{}.{} is {}", spec.name, field.name, field.id);
                }
            }
        }
    }
    let stream = StreamId::new(3).unwrap();
    assert_eq!(stream.get(), 3);
}

/// `ERROR` names its request like any other answer.
fn is_greeting(name: &str) -> bool {
    ["HELLO", "HELLO_OK", "PING", "PONG", "DETACH", "DETACHED"].contains(&name)
}

#[test]
fn every_request_names_its_answer() {
    let named = |name: &str| {
        SETS.iter()
            .flat_map(|(_, s)| s.iter())
            .any(|s| s.name == name)
    };
    for (_, specs) in SETS {
        for spec in specs.iter().filter(|spec| !spec.answer.is_empty()) {
            assert!(named(spec.answer), "{} => {}", spec.name, spec.answer);
        }
        for spec in specs.iter().filter(|spec| spec.answer.is_empty()) {
            let waits = spec.byte < 0x80 && spec.fields.iter().any(|f| f.name == "caller");
            assert!(!waits, "{} is a request without an answer", spec.name);
        }
    }
}

/// Whoever names a request by its operation gets that back, done or not.
/// `APPLIED` has it inside its record, whose shape is checked above.
#[test]
fn every_answer_names_the_operation() {
    let mut answers = BTreeSet::from(["ERROR"]);
    for spec in SETS[0].1 {
        if spec.fields.iter().any(|field| field.name == "operation") {
            answers.insert(spec.answer);
        }
    }
    assert!(answers.remove("APPLIED"));
    assert_eq!(answers.len(), 4, "{answers:?}");
    for spec in SETS[2].1.iter().filter(|spec| answers.contains(spec.name)) {
        let field = spec.fields.iter().find(|field| field.name == "operation");
        assert!(field.is_some_and(|field| !field.required), "{}", spec.name);
    }
}

/// Typing, output, sizes and everything else sent per key or per chunk.
#[test]
fn nothing_sent_per_key_or_per_chunk_holds_json() {
    const OFTEN: [&str; 12] = [
        "INPUT",
        "RESIZE",
        "VIEW_UP",
        "VIEW_SHOWN",
        "OUTPUT",
        "CUT_CHUNK",
        "VIEW_DOWN",
        "BLOCK_INPUT",
        "BLOCK_RESIZE",
        "BLOCK_OUTPUT",
        "BLOCK_SNAPSHOT",
        "CREDIT",
    ];
    let records = records();
    let specs = SETS.iter().flat_map(|(_, specs)| specs.iter());
    let often: Vec<_> = specs.filter(|spec| OFTEN.contains(&spec.name)).collect();
    assert_eq!(often.len(), OFTEN.len());
    for spec in often {
        for field in spec.fields {
            assert!(
                !records.contains_key(field.ty),
                "{}.{}",
                spec.name,
                field.name
            );
        }
    }
    // A log's records may name a person, which nothing that streams does.
    for name in ["LOG_RECORD", "BLOCK_LOG"] {
        let mut specs = SETS.iter().flat_map(|(_, specs)| specs.iter());
        let spec = specs.find(|spec| spec.name == name).unwrap();
        let json: Vec<_> = spec
            .fields
            .iter()
            .filter(|f| records.contains_key(f.ty))
            .collect();
        assert!(
            matches!(json[..], [by] if by.name == "by" && !by.required),
            "{name}"
        );
    }
}
