//! What a hostile peer can make the reader spend, before anyone has checked
//! who it is.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::BTreeSet;
use std::iter::repeat_n;

use bytes::Bytes;
use phux_protocol::v2::Fault;
use phux_wire_fixtures::v2::{Sample, messages};
use serde_json::{Value, json};

use crate::schema;
use crate::support::{build, fields};

std::thread_local! {
    static LIVE: Cell<isize> = const { Cell::new(0) };
    static PEAK: Cell<isize> = const { Cell::new(0) };
}

struct Probe;

fn note(change: isize) {
    let _ = LIVE.try_with(|live| {
        live.set(live.get() + change);
        let _ = PEAK.try_with(|peak| peak.set(peak.get().max(live.get())));
    });
}

// SAFETY: forwards every call to `System` unchanged; the only addition is
// bumping thread-local `Cell`s, which never touch the returned memory.
unsafe impl GlobalAlloc for Probe {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note(layout.size().cast_signed());
        // SAFETY: the caller upholds `alloc`'s layout contract.
        unsafe { System.alloc(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note(new_size.cast_signed() - layout.size().cast_signed());
        // SAFETY: the caller upholds `realloc`'s pointer/layout contract.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        note(-layout.size().cast_signed());
        // SAFETY: the caller upholds `dealloc`'s pointer/layout pairing.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static PROBE: Probe = Probe;

/// The most memory `body` held at once.
fn peak(body: impl FnOnce()) -> usize {
    let before = LIVE.get();
    PEAK.set(before);
    body();
    (PEAK.get() - before).cast_unsigned()
}

const MIB: usize = 1024 * 1024;

/// Text that takes the most memory for its size, about `size` bytes of it.
fn junk(size: usize) -> [(&'static str, String); 5] {
    let list = |item: &str| format!("[{}0]", format!("{item},").repeat(size / (item.len() + 1)));
    let deep = 200;
    let keys = (0..size / 8)
        .map(|n| format!("\"{n:x}\":0"))
        .collect::<Vec<_>>();
    let inner = list("0");
    let inner = &inner[..inner.len().saturating_sub(2 * deep + 1)];
    let inner = inner.trim_end_matches(',');
    [
        ("numbers", list("0")),
        ("objects", list("{}")),
        ("words", list("\"\"")),
        ("keys", format!("{{{}}}", keys.join(","))),
        (
            "depth",
            format!("{}{inner}{}", "[".repeat(deep), "]".repeat(deep + 1)),
        ),
    ]
}

/// `record` with `junk` in a field nobody knows, at its root and in the first
/// object inside it.
fn filled(record: &Value, junk: &str) -> Vec<String> {
    let mut all = Vec::new();
    for path in [
        "",
        "/party",
        "/open/block",
        "/session",
        "/change",
        "/status",
        "/party/principal",
        "/change/session/attrs",
        "/change/session/attrs/repository",
        "/blocks/0/block/facts",
        "/blocks/0/block/started_by/party",
        "/session/attrs/repository",
        "/session_create/tabs/0/layout/split",
        "/ended/outcome/exited",
    ] {
        let mut record = record.clone();
        let Some(Value::Object(at)) = record.pointer_mut(path) else {
            continue;
        };
        at.insert("zzz".to_owned(), json!("JUNK"));
        all.push(record.to_string().replace("\"JUNK\"", junk));
    }
    all
}

fn worst(message: &Sample, size: impl Fn(usize) -> usize) -> Vec<(usize, usize, String)> {
    let known = schema::records();
    let mut all = Vec::new();
    let whole = fields(&message.frame());
    for (at, (id, value)) in whole.iter().enumerate() {
        let spec = message.spec();
        let field = spec.fields.iter().find(|field| field.id == *id).unwrap();
        if !known.contains_key(field.ty) {
            continue;
        }
        let record: Value = serde_json::from_slice(value).unwrap();
        let all_junk = junk(size(schema::limit_of(field.ty)));
        for (kind, junk) in all_junk {
            for text in filled(&record, &junk) {
                let mut fields = whole.clone();
                fields[at].1 = text.into_bytes();
                let frame = build(spec.byte, &fields);
                let used = peak(|| drop(message.try_read_like(&frame)));
                all.push((
                    used,
                    frame.len(),
                    format!("{}.{} {kind}", spec.name, field.name),
                ));
            }
        }
    }
    all
}

/// Everything a client or a creator may send, filled to its limit with what
/// takes the most memory.
#[test]
fn no_message_to_a_server_takes_much_memory() {
    for message in messages().iter().filter(|m| matches!(m, Sample::Up(_))) {
        for (used, size, what) in worst(message, |limit| limit * 9 / 10) {
            // Copies are few, and none is per level. The most is taken when
            // `serde_json` keeps the order of members, as in `phux` itself.
            assert!(used < 160 * size + MIB / 4, "{what}: {used} for {size}");
            assert!(
                used < 32 * MIB,
                "{what}: {used} bytes for a frame of {size}"
            );
        }
    }
}

/// The same for what another host may send through a hub, whose parts are
/// larger.
#[test]
fn no_message_from_a_server_takes_too_much_memory() {
    let mut seen = BTreeSet::new();
    for message in messages().iter().filter(|m| matches!(m, Sample::Down(_))) {
        let mut records = message.spec().fields.iter();
        if !records.any(|field| schema::limit_of(field.ty) > MIB / 2 && seen.insert(field.ty)) {
            continue;
        }
        for (used, size, what) in worst(message, |limit| limit * 9 / 10) {
            assert!(
                used < 128 * size + MIB,
                "{what}: {used} bytes for a frame of {size}"
            );
        }
    }
}

/// A frame as large as frames get is refused for the size of its record,
/// before any of it is read.
#[test]
fn a_record_over_its_limit_costs_nothing() {
    let known = schema::records();
    let huge = vec![b'['; 15 * MIB];
    let mut seen = BTreeSet::new();
    for message in messages() {
        let spec = message.spec();
        for (at, field) in spec.fields.iter().enumerate() {
            if !known.contains_key(field.ty) || !seen.insert(field.ty) {
                continue;
            }
            let mut all = fields(&message.frame());
            all[at].1.clone_from(&huge);
            let frame = build(spec.byte, &all);
            let used = peak(|| {
                let error = message.try_read_like(&frame).unwrap_err();
                assert_eq!(error.fault, Fault::Long(field.ty));
            });
            // What the fields before it hold.
            assert!(used < MIB, "{}.{}: {used}", spec.name, field.name);
        }
    }
    assert!(seen.len() > 20);
}

/// `depth` answers inside each other, around a long list.
fn nested_reply(depth: usize, size: usize) -> Vec<u8> {
    let open = "{\"several\":{\"a\":".repeat(depth);
    let list = repeat_n("0", size / 2).collect::<Vec<_>>().join(",");
    format!("{open}{{\"fields\":[{list}]}}{}", "}}".repeat(depth)).into_bytes()
}

/// Several questions may not hold several again: each level once kept a copy
/// of everything inside it.
#[test]
fn nesting_never_multiplies_memory() {
    let find = |name: &str| messages().into_iter().find(|m| m.name() == name).unwrap();
    let answer = find("ASK_ANSWER");
    let sent = |reply: Vec<u8>| {
        let mut all = fields(&answer.frame());
        all.iter_mut().find(|(id, _)| *id == 8).unwrap().1 = reply;
        build(answer.frame()[4], &all)
    };
    assert!(answer.try_read_like(&sent(nested_reply(1, 100))).is_ok());
    for depth in [2, 3, 50, 120] {
        let frame = sent(nested_reply(depth, 48 * 1024));
        let used = peak(|| {
            let error = answer.try_read_like(&frame).unwrap_err();
            assert!(!error.fault.is_unknown(), "{error}");
        });
        assert!(used < 16 * MIB, "{depth} levels took {used}");
    }
    let item = |form: &Value| json!([{"id": "a", "title": "A", "note": null, "form": form}]);
    let mut form = json!("confirm");
    for depth in 1..4 {
        form = json!({"several": {"items": item(&form)}});
        let mut ask = phux_wire_fixtures::v2::record("Ask").swap_remove(0);
        ask["form"] = form.clone();
        let asked = find("BLOCK_ASK");
        let mut all = fields(&asked.frame());
        all.iter_mut().find(|(id, _)| *id == 7).unwrap().1 = ask.to_string().into_bytes();
        let read = asked.try_read_like(&build(asked.frame()[4], &all));
        assert_eq!(read.is_ok(), depth == 1, "{depth}");
    }
}

/// The deepest record there can be, on half the stack a Rust thread gets.
///
/// A debug build in which `serde_json` keeps the order of members, as the
/// whole workspace's does, needs more than 512 KiB of it.
#[test]
fn the_deepest_record_fits_a_small_stack() {
    let frames: Vec<(Sample, Bytes)> = messages()
        .into_iter()
        .flat_map(|message| {
            let known = schema::records();
            let whole = fields(&message.frame());
            let spec = message.spec();
            let mut all = Vec::new();
            for (at, (id, value)) in whole.iter().enumerate() {
                let field = spec.fields.iter().find(|field| field.id == *id).unwrap();
                if !known.contains_key(field.ty) {
                    continue;
                }
                let record: Value = serde_json::from_slice(value).unwrap();
                let deep = format!("{}{}", "[".repeat(250), "]".repeat(250));
                for text in filled(&record, &deep) {
                    let mut fields = whole.clone();
                    fields[at].1 = text.into_bytes();
                    all.push((message.clone(), build(spec.byte, &fields)));
                }
            }
            all
        })
        .collect();
    assert!(frames.len() > 50);
    let small = std::thread::Builder::new().stack_size(1024 * 1024);
    let read = small.spawn(move || {
        for (message, frame) in &frames {
            drop(message.try_read_like(frame));
        }
    });
    read.unwrap().join().unwrap();
}
