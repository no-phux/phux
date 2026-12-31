//! Facts that are not stored, as whoever reports them would write them.

use phux_core::block::{BlockKey, BlockRef, Model};
use phux_protocol::v2 as wire;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

fn read<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).unwrap()
}

pub fn status(activity: &str, title: &str) -> wire::Kept<wire::Status> {
    read(json!({"title": title, "activity": activity}))
}

pub fn ask(id: &str, revision: u64) -> wire::Ask {
    read(json!({
        "id": id, "revision": revision, "title": "go on?", "form": "confirm",
        "answerable": true, "exact": true,
    }))
}

fn client(id: u32) -> Value {
    json!({"id": id, "name": format!("client {id}")})
}

pub fn size(owner: u32, width: u32) -> wire::Kept<wire::SizeOwner> {
    let size = json!({"width": width, "height": 24, "unit": "cells"});
    read(json!({"size": size, "owner": client(owner), "pinned": false, "waiting": []}))
}

pub fn typed(id: u32) -> wire::Kept<wire::LastTyped> {
    read(json!({"client": client(id), "platform": "ios", "remote": true}))
}

/// A block alone may type, under its own name.
pub fn lease(model: &Model, by: BlockKey) -> wire::Kept<wire::InputLease> {
    let block = BlockRef {
        host: model.host(),
        block: by,
    };
    let label = model.block(by).and_then(|block| block.name.clone());
    let by = json!({"party": {"block": block}, "evidence": "issued", "label": label});
    read(json!({"holder": client(1), "by": by}))
}

pub fn down() -> wire::Kept<wire::Down> {
    read(json!({"why": "creator_away"}))
}

pub fn client_line(id: u32, zoomed: bool) -> wire::ClientLine {
    read(json!({"client": client(id), "zoomed": zoomed}))
}

pub fn host_line(host: u8, link: &str) -> wire::HostLine {
    let host = wire::HostKey::from_bytes([host; 16]);
    read(json!({"host": host, "name": "attic", "link": link}))
}

pub fn looked(model: &Model, block: BlockKey, up_to: u64) -> wire::Looked {
    let block = BlockRef {
        host: model.host(),
        block,
    };
    read(json!({"blocks": [{"block": block, "up_to": up_to}]}))
}
