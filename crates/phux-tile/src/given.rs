//! What a tile is given: the arguments of its methods, and content that
//! somebody has it show.

use phux_core::block::{MAX_SAVED_BYTES, Opaque};
use phux_core::escape_command;
use phux_protocol::v2::host::JSON;
use phux_resource::creator::{Call, CallFailed, MAX_SNAPSHOT_BYTES, Report, Rows};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::Said;

/// The arguments of a call. Who has nothing to say may say nothing.
///
/// # Errors
///
/// They are something else.
pub fn args<T: DeserializeOwned>(call: &Call) -> Result<T, CallFailed> {
    let bytes: &[u8] = if call.args.bytes.is_empty() {
        b"{}"
    } else {
        &call.args.bytes
    };
    serde_json::from_slice(bytes).map_err(|why| refused(why.to_string()))
}

/// It is not done, for what was asked is not right.
#[must_use]
pub const fn refused(why: String) -> CallFailed {
    CallFailed::Refused { why }
}

/// It went wrong.
#[must_use]
pub const fn failed(why: String) -> CallFailed {
    CallFailed::Failed { why }
}

/// An answer in JSON.
#[must_use]
pub fn answer(value: &Value) -> Opaque {
    Opaque {
        format: "application/json".into(),
        bytes: value.to_string().into_bytes().into(),
    }
}

/// The rows that a search asked for.
///
/// # Errors
///
/// They cannot be written.
pub fn rows(all: &Rows, up: u32) -> Result<Opaque, CallFailed> {
    let bytes = serde_json::to_vec(&all.block(up)).map_err(|why| failed(why.to_string()))?;
    Ok(Opaque {
        format: JSON.into(),
        bytes: bytes.into(),
    })
}

/// The content of a call, unless a tile that shows `formats` cannot be that.
///
/// # Errors
///
/// It is something else, too large, or a text that is none.
pub fn content(given: Opaque, formats: &[&str]) -> Result<Opaque, CallFailed> {
    let format = &*given.format;
    if !formats.contains(&format) {
        let format = format.escape_default().take(80).collect::<String>();
        return Err(refused(format!("it cannot show {format}")));
    }
    if given.bytes.len() > MAX_SNAPSHOT_BYTES {
        let most = MAX_SNAPSHOT_BYTES / (1024 * 1024);
        return Err(refused(format!("that is more than {most} MiB")));
    }
    if !format.starts_with("image/") && std::str::from_utf8(&given.bytes).is_err() {
        return Err(refused(format!("that is no {format}: it is not UTF-8")));
    }
    Ok(given)
}

/// Have the server keep it. Of one that is too large, nothing: an older one
/// must not come back in its place.
#[must_use]
pub fn keep(content: &Opaque) -> Said {
    let saved = if content.bytes.len() <= MAX_SAVED_BYTES {
        content.clone()
    } else {
        Opaque {
            format: "text/plain".into(),
            bytes: b"This was too large to be kept over a restart. Show it again."
                .as_slice()
                .into(),
        }
    };
    Said::Report(Report::BlockKeep { saved })
}

/// What a person reads of a tile called `name` before it is started again. What
/// an earlier run left can be long, or a picture.
#[must_use]
pub fn left(name: &str, kept: Option<&Opaque>) -> String {
    let one = |text: &str| escape_command(&[text.to_owned()]);
    let left = kept.map_or_else(
        || "with nothing in it yet".to_owned(),
        |kept| {
            let (length, format) = (kept.bytes.len(), one(&kept.format));
            format!("with what an earlier run left in it: {length} bytes of {format}")
        },
    );
    format!("{}\n{left}", one(name))
}
