//! Stream a single byte range so an interrupted phone download can resume.
use std::fs::File;
use std::io::{self, Read as _, Seek as _, SeekFrom};
use std::ops::Range;

use tiny_http::{Method, Request, Response, StatusCode};

use super::header;

fn bounds(spec: &str, size: u64) -> Option<Range<u64>> {
    let (start, end) = spec.split_once('-')?;
    if start.is_empty() {
        return Some(size.saturating_sub(end.parse().ok()?)..size);
    }
    let start = start.parse().ok()?;
    let limit = if end.is_empty() {
        size
    } else {
        end.parse::<u64>().ok()?.saturating_add(1).min(size)
    };
    Some(start..limit)
}

fn field<'a>(request: &'a Request, name: &'static str) -> Option<&'a str> {
    request
        .headers()
        .iter()
        .find(|h| h.field.equiv(name))
        .map(|h| h.value.as_str())
}

pub(super) fn send(request: Request, mut file: File) -> io::Result<()> {
    let meta = file.metadata()?;
    let size = meta.len();
    // Each published IPA has its own immutable URL.
    let modified = meta
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let tag = format!("\"{size:x}-{:x}\"", modified.as_nanos());
    let mut headers = vec![
        header("Accept-Ranges", "bytes")?,
        header("ETag", &tag)?,
        header("Content-Type", "application/octet-stream")?,
    ];
    let range = field(&request, "Range")
        .filter(|_| request.method() == &Method::Get)
        .filter(|_| field(&request, "If-Range").is_none_or(|value| value == tag))
        .and_then(|value| value.strip_prefix("bytes="))
        .and_then(|spec| bounds(spec, size));
    let Some(range) = range else {
        let response = Response::from_file(file).with_chunked_threshold(usize::MAX);
        return request.respond(headers.into_iter().fold(response, Response::with_header));
    };
    if range.is_empty() {
        return request.respond(
            Response::empty(416).with_header(header("Content-Range", &format!("bytes */{size}"))?),
        );
    }
    let length = range.end - range.start;
    file.seek(SeekFrom::Start(range.start))?;
    headers.push(header(
        "Content-Range",
        &format!("bytes {}-{}/{size}", range.start, range.end - 1),
    )?);
    let response = Response::new(
        StatusCode(206),
        headers,
        file.take(length),
        usize::try_from(length).ok(),
        None,
    );
    request.respond(response.with_chunked_threshold(usize::MAX))
}
