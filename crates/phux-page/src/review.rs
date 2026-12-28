//! What starts when a page or a document is opened again, for who reads it
//! before a yes.

use phux_core::block::Opaque;
use phux_core::escape_command;
use phux_resource::creator::{StartSummary, status_line};
use serde_json::Value;

use crate::address::{address, outward};
use crate::declare::{DOCUMENT, FORMAT, Options};
use crate::document;

/// What starts from `saved` when an earlier run left `kept`, and what a person
/// should know of that.
pub(crate) fn review(flavor: &str, saved: Opaque, kept: Option<&Opaque>) -> (Opaque, StartSummary) {
    if flavor == DOCUMENT {
        let options: document::Options = serde_json::from_slice(&saved.bytes).unwrap_or_default();
        let whole = Some(left(&options.name, kept));
        let summary = StartSummary {
            whole,
            ..StartSummary::default()
        };
        return (saved, summary);
    }
    let Ok(options) = Options::read(&saved.bytes) else {
        return (saved, StartSummary::default());
    };
    let last = kept.and_then(url_in);
    let network = if options.network {
        "with network: "
    } else {
        ""
    };
    match (options.shown.clone(), last) {
        (Some(name), None) => {
            let summary = StartSummary {
                note: status_line(&format!("{network}{name}")),
                whole: Some(left(&name, kept)),
                ..StartSummary::default()
            };
            (saved, summary)
        }
        (Some(name), Some(last)) => {
            let summary = goes_to(&last, Some(&name));
            let note = summary
                .note
                .and_then(|note| status_line(&format!("{network}{note}")));
            (saved, StartSummary { note, ..summary })
        }
        (None, last) => {
            let first = address(&options.url).unwrap_or_else(|_| options.url.clone());
            let Some(last) = last.filter(|last| *last != first) else {
                return (saved, goes_to(&first, None));
            };
            let summary = goes_to(&last, Some(&first));
            let options = Options {
                url: last,
                ..options
            };
            let bytes = serde_json::to_vec(&options).unwrap_or_default().into();
            (Opaque { bytes, ..saved }, summary)
        }
    }
}

/// Where an earlier run was, if that is what it kept.
pub(crate) fn url_in(kept: &Opaque) -> Option<String> {
    if *kept.format != *FORMAT {
        return None;
    }
    let kept: Value = serde_json::from_slice(&kept.bytes).ok()?;
    address(kept["url"].as_str()?).ok()
}

/// It begins at `url`, and was opened as `first`. What comes after a path can
/// do something too.
fn goes_to(url: &str, first: Option<&str>) -> StartSummary {
    let note = status_line(&outward(url));
    let whole = (outward(url) != url || first.is_some()).then(|| {
        let first =
            first.map(|first| format!("where it was last; it was opened as {}", one(first)));
        let lines: Vec<_> = [Some(one(url)), first].into_iter().flatten().collect();
        lines.join("\n")
    });
    StartSummary {
        note,
        whole,
        ..StartSummary::default()
    }
}

/// What an earlier run left can be long, or a picture.
fn left(name: &str, kept: Option<&Opaque>) -> String {
    let left = kept.map_or_else(
        || "with nothing in it yet".to_owned(),
        |kept| {
            let (length, format) = (kept.bytes.len(), one(&kept.format));
            format!("with what an earlier run left in it: {length} bytes of {format}")
        },
    );
    format!("{}\n{left}", one(name))
}

fn one(text: &str) -> String {
    escape_command(&[text.to_owned()])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::declare::FLAVOR;

    fn options(said: &str) -> Opaque {
        Opaque {
            format: FORMAT.into(),
            bytes: said.as_bytes().to_vec().into(),
        }
    }

    fn reads(flavor: &str, said: &str, kept: Option<&Opaque>) -> (Option<String>, Option<String>) {
        let (_, summary) = review(flavor, options(said), kept);
        (summary.note, summary.whole)
    }

    #[test]
    fn a_page_says_where_it_begins() {
        let page = |said, kept| reads(FLAVOR, said, kept);
        let some = |text: &str| Some(text.to_owned());
        assert_eq!(
            page(r#"{"url": "http://a.b/c"}"#, None),
            (some("http://a.b/c"), None)
        );
        assert_eq!(
            page(r#"{"url": "http://me:key@a.b/c?do=it"}"#, None),
            (some("http://a.b/c…"), some("http://me:key@a.b/c?do=it"))
        );
        assert_eq!(page(r#"{"browser": "sh"}"#, None), (None, None));

        // It went somewhere else, and goes on there.
        let kept = options(r#"{"url": "http://c.d/?x=1"}"#);
        let (starts, summary) = review(FLAVOR, options(r#"{"url": "http://a.b/"}"#), Some(&kept));
        let starts = Options::read(&starts.bytes).map(|options| options.url);
        assert_eq!(starts, Ok("http://c.d/?x=1".to_owned()));
        assert_eq!(summary.note, some("http://c.d/…"));
        let whole = "http://c.d/?x=1\nwhere it was last; it was opened as http://a.b/";
        assert_eq!(summary.whole, some(whole));
        assert_eq!(
            page(r#"{"url": "http://c.d/?x=1"}"#, Some(&kept)).1,
            some("http://c.d/?x=1")
        );
    }

    #[test]
    fn what_was_left_in_it_is_said() {
        let kept = Opaque {
            format: "text/html".into(),
            bytes: b"<p>".as_slice().into(),
        };
        let left = "with what an earlier run left in it: 3 bytes of text/html";
        let network = r#"{"shown": "a?b", "network": true}"#;
        assert_eq!(
            reads(FLAVOR, network, Some(&kept)),
            (
                Some("with network: a?b".into()),
                Some(format!("a?b\n{left}"))
            )
        );
        // It went to an address from there.
        let kept = options(r#"{"url": "http://c.d/"}"#);
        let (note, whole) = reads(FLAVOR, network, Some(&kept));
        assert_eq!(note.as_deref(), Some("with network: http://c.d/"));
        assert!(whole.is_some_and(|whole| whole.starts_with("http://c.d/\n")));
        let kept = Opaque {
            format: "text/html".into(),
            bytes: b"<p>".as_slice().into(),
        };
        let document = r#"{"name": "plan\n"}"#;
        let (note, whole) = reads(DOCUMENT, document, Some(&kept));
        assert_eq!((note, whole), (None, Some(format!("plan\\u{{a}}\n{left}"))));
        let (_, whole) = reads(DOCUMENT, document, None);
        assert!(whole.is_some_and(|whole| whole.ends_with("nothing in it yet")));
    }
}
