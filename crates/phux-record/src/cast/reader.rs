use std::collections::BTreeMap;
use std::io::BufRead;

use super::{CastEvent, CastHeader, CastTheme, CastVersion, EventCode, secs_to_ms};
use crate::error::RecordError;

/// Read a v2 or v3 asciicast, normalizing both onto absolute milliseconds.
///
/// Unknown event codes are skipped (their v3 interval still advances the
/// clock). Blank and `#` comment lines are ignored. asciicast v1 is rejected.
pub fn read_cast<R: BufRead>(src: R) -> Result<(CastHeader, Vec<CastEvent>), RecordError> {
    let mut lines = src.lines();
    let header_line = read_header_line(&mut lines)?;
    let (header, version) = parse_header_line(&header_line)?;
    let events = read_events(lines, version == CastVersion::V3)?;
    Ok((header, events))
}

/// The first non-blank line, which is where the header must be.
fn read_header_line<R: BufRead>(lines: &mut std::io::Lines<R>) -> Result<String, RecordError> {
    for line in lines {
        let line = line?;
        if !line.trim().is_empty() {
            return Ok(line);
        }
    }
    Err(RecordError::Cast("input is empty".to_owned()))
}

/// Parse the header line, dispatching on its declared `version`.
fn parse_header_line(line: &str) -> Result<(CastHeader, CastVersion), RecordError> {
    let raw: serde_json::Value = serde_json::from_str(line)
        .map_err(|err| RecordError::Cast(format!("header is not JSON: {err}")))?;
    let version = raw
        .get("version")
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| RecordError::Cast("header has no numeric `version`".to_owned()))?;

    match version {
        2 => Ok((
            parse_header(&raw, &raw, "", "width", "height")?,
            CastVersion::V2,
        )),
        3 => {
            let term = raw
                .get("term")
                .ok_or_else(|| RecordError::Cast("v3 header has no `term` object".to_owned()))?;
            let header = parse_header(&raw, term, "term.", "cols", "rows")?;
            Ok((header, CastVersion::V3))
        }
        1 => Err(RecordError::Cast(
            "asciicast v1 is not supported; re-record or convert with `asciinema convert`"
                .to_owned(),
        )),
        other => Err(RecordError::Cast(format!(
            "unknown asciicast version {other}; this build reads v2 and v3"
        ))),
    }
}

/// Read every event line onto the absolute-millisecond timebase; `relative`
/// says whether stamps are v3 intervals.
fn read_events<R: BufRead>(
    lines: std::io::Lines<R>,
    relative: bool,
) -> Result<Vec<CastEvent>, RecordError> {
    let mut events = Vec::new();
    let mut clock = 0_u64;
    for line in lines {
        let line = line?;
        let trimmed = line.trim();
        // v3 permits `#` comments; tolerating them in v2 costs nothing.
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let event = parse_event_line(trimmed)?;
        // Advance before the skip so an unknown code cannot shift later v3
        // events. v2 stamps are clamped monotonic.
        clock = if relative {
            clock.saturating_add(event.ms)
        } else {
            event.ms.max(clock)
        };
        let Some(code) = EventCode::from_code(&event.code) else {
            continue;
        };
        events.push(CastEvent {
            time_ms: clock,
            code,
            data: event.data,
        });
    }

    Ok(events)
}

/// One event line's fields, before the code is resolved or the clock folded
/// in. `ms` is absolute in v2 and an interval in v3.
#[derive(Debug)]
struct RawEvent {
    ms: u64,
    code: String,
    data: String,
}

/// Split one event line into its three JSON array slots.
fn parse_event_line(line: &str) -> Result<RawEvent, RecordError> {
    let parsed: serde_json::Value = serde_json::from_str(line)
        .map_err(|err| RecordError::Cast(format!("event line is not JSON: {err}")))?;
    let items = parsed
        .as_array()
        .ok_or_else(|| RecordError::Cast("event line is not a JSON array".to_owned()))?;
    let secs = items
        .first()
        .and_then(serde_json::Value::as_f64)
        .ok_or_else(|| RecordError::Cast("event line has no numeric time".to_owned()))?;
    let code = items
        .get(1)
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| RecordError::Cast("event line has no string code".to_owned()))?
        .to_owned();
    let data = items
        .get(2)
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_owned();

    Ok(RawEvent {
        ms: secs_to_ms(secs),
        code,
        data,
    })
}

/// Parse the fields shared by both header versions. `dims` holds the size
/// and theme keys (the header itself in v2, `term` in v3).
fn parse_header(
    raw: &serde_json::Value,
    dims: &serde_json::Value,
    prefix: &str,
    cols_key: &str,
    rows_key: &str,
) -> Result<CastHeader, RecordError> {
    Ok(CastHeader {
        cols: dim(dims.get(cols_key), &format!("{prefix}{cols_key}"))?,
        rows: dim(dims.get(rows_key), &format!("{prefix}{rows_key}"))?,
        timestamp: raw.get("timestamp").and_then(serde_json::Value::as_u64),
        idle_time_limit: raw
            .get("idle_time_limit")
            .and_then(serde_json::Value::as_f64),
        command: opt_string(raw.get("command")),
        title: opt_string(raw.get("title")),
        env: parse_env(raw.get("env")),
        theme: parse_theme(dims.get("theme")),
    })
}

fn dim(value: Option<&serde_json::Value>, name: &str) -> Result<u16, RecordError> {
    let n = value
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| RecordError::Cast(format!("header has no numeric `{name}`")))?;
    u16::try_from(n).map_err(|_| RecordError::Cast(format!("header `{name}` = {n} exceeds u16")))
}

fn opt_string(value: Option<&serde_json::Value>) -> Option<String> {
    value
        .and_then(serde_json::Value::as_str)
        .map(ToOwned::to_owned)
}

fn parse_env(value: Option<&serde_json::Value>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    if let Some(obj) = value.and_then(serde_json::Value::as_object) {
        for (key, item) in obj {
            if let Some(text) = item.as_str() {
                out.insert(key.clone(), text.to_owned());
            }
        }
    }
    out
}

fn parse_theme(value: Option<&serde_json::Value>) -> Option<CastTheme> {
    let obj = value?;
    Some(CastTheme {
        fg: parse_hex(obj.get("fg")?.as_str()?)?,
        bg: parse_hex(obj.get("bg")?.as_str()?)?,
        palette: parse_palette(obj.get("palette")?)?,
    })
}

/// The spec shape is a colon-delimited string; accept arrays on read too.
fn parse_palette(raw: &serde_json::Value) -> Option<Vec<[u8; 3]>> {
    let palette: Vec<[u8; 3]> = match raw {
        serde_json::Value::String(text) => text.split(':').filter_map(parse_hex).collect(),
        serde_json::Value::Array(items) => items
            .iter()
            .filter_map(|item| parse_hex(item.as_str()?))
            .collect(),
        _ => return None,
    };
    matches!(palette.len(), 8 | 16).then_some(palette)
}

/// Parse `#rrggbb` (or bare `rrggbb`) into a byte triple.
fn parse_hex(text: &str) -> Option<[u8; 3]> {
    let body = text.strip_prefix('#').unwrap_or(text);
    if body.len() != 6 || !body.is_ascii() {
        return None;
    }
    let mut out = [0_u8; 3];
    for (slot, chunk) in out.iter_mut().zip(0..3) {
        let start = chunk * 2;
        let pair = body.get(start..start + 2)?;
        *slot = u8::from_str_radix(pair, 16).ok()?;
    }
    Some(out)
}
