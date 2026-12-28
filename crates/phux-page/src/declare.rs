//! What this creator says of itself.

use phux_resource::creator::{CONTRACT, status_line};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::address::outward;
use crate::document::{FORMATS, WRITE};

/// The name it registers under. Names that begin with `phux.` are for what is
/// built into the server.
pub const CREATOR: &str = "sh.phux.page";
/// A page of the web.
pub const FLAVOR: &str = "page";
/// A text or a picture that somebody gave.
pub const DOCUMENT: &str = "document";
/// What a document shows.
pub(crate) const CONTENT: &str = "content";
/// How its options, its methods' arguments and most answers are written.
pub const FORMAT: &str = "application/json";

/// Pictures that move well, for who can draw them.
pub(crate) const PICTURE: &str = "picture";
/// The same without loss, for who can draw nothing else.
pub(crate) const SHARP: &str = "sharp";
pub(crate) const JPEG: &str = "image/jpeg";
pub(crate) const PNG: &str = "image/png";

/// How a page is opened.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// Its address.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url: String,
    /// It has none: this is what it is called, and [`WRITE`] brings its HTML.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shown: Option<String>,
    /// Whether one without an address may reach the network.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub network: bool,
}

impl Options {
    /// What a person should know before a page with these opens. Everyone in the
    /// session reads it once the page has ended.
    pub(crate) fn note(self) -> Option<String> {
        match self.shown {
            Some(name) if self.network => status_line(&format!("with network: {name}")),
            Some(name) => status_line(&name),
            None => status_line(&outward(&self.url)),
        }
    }

    /// The whole address, if the note leaves something out. What comes after a
    /// path can do something too.
    pub(crate) fn whole(self) -> Option<String> {
        let is_address = self.shown.is_none();
        (is_address && outward(&self.url) != self.url).then_some(self.url)
    }

    /// Read what somebody asked for. Whoever may open a page must not thereby
    /// run a program, so it cannot name one.
    pub(crate) fn read(options: &[u8]) -> Result<Self, String> {
        let broken = |why| format!("its options are not right: {why}");
        let said: Value = serde_json::from_slice(options).map_err(broken)?;
        let names = said.as_object().into_iter().flat_map(|said| said.keys());
        let known = ["url", "shown", "network"];
        if let Some(name) = names
            .into_iter()
            .find(|name| !known.contains(&name.as_str()))
        {
            let name = name.escape_default().take(40).collect::<String>();
            return Err(if matches!(&*name, "browser" | "args") {
                format!(
                    "a page cannot say its {name}: `[defaults] browser` in config.toml, where \
                     the pages run, says which browser shows them and with what"
                )
            } else {
                format!("a page has no option {name}")
            });
        }
        serde_json::from_value(said).map_err(broken)
    }
}

/// What a method is to those who may use it.
struct Method {
    name: &'static str,
    reads: bool,
    args: Value,
}

fn methods() -> Vec<Method> {
    let writes = |name, args| Method {
        name,
        reads: false,
        args,
    };
    let reads = |name| Method {
        name,
        reads: true,
        args: object(&json!({}), &[]),
    };
    let number = json!({"type": "number"});
    let text = json!({"type": "string"});
    let none = || object(&json!({}), &[]);
    vec![
        writes("navigate", object(&json!({"url": text}), &["url"])),
        writes("back", none()),
        writes("forward", none()),
        writes("reload", none()),
        writes(
            "click",
            object(&json!({"x": number, "y": number, "node": text}), &[]),
        ),
        writes(
            "drag",
            object(
                &json!({"x1": number, "y1": number, "x2": number, "y2": number}),
                &["x1", "y1", "x2", "y2"],
            ),
        ),
        writes("type", object(&json!({"text": text}), &["text"])),
        writes("paste", object(&json!({"text": text}), &["text"])),
        writes("key", object(&json!({"key": text}), &["key"])),
        writes(
            "scroll",
            object(
                &json!({"dx": number, "dy": number, "x": number, "y": number}),
                &["dx", "dy"],
            ),
        ),
        // Its argument is the HTML itself.
        writes(WRITE, json!({})),
        reads("copy"),
        reads("tree"),
        reads("look"),
    ]
}

fn object(properties: &Value, required: &[&str]) -> Value {
    json!({
        "type": "object", "properties": properties, "required": required,
        "additionalProperties": false,
    })
}

fn need(verb: &str) -> Value {
    json!({"verbs": [verb], "class": "page"})
}

fn method(method: &Method) -> Value {
    json!({
        "name": method.name,
        "effect": if method.reads { "read" } else { "write" },
        "need": need(if method.reads { "observe" } else { "input" }),
        "drives": !method.reads,
        "args_schema": method.args.to_string(),
        "repeat": if method.reads { "safe" } else { "once" },
        "timeout_ms": 30_000,
    })
}

/// It reaches nothing, so it takes no more than any other block.
fn document() -> Value {
    json!({
        "name": DOCUMENT,
        "title": "Document",
        "options_schema": object(&json!({"name": {"type": "string"}}), &[]).to_string(),
        "options_format": FORMAT,
        "outputs": [{
            "name": CONTENT, "delivery": "snapshot", "formats": FORMATS,
            "watch": {"verbs": ["observe"]},
        }],
        "methods": [{
            "name": WRITE, "effect": "write", "need": {"verbs": ["input"]},
            "repeat": "safe", "timeout_ms": 30_000,
        }],
        "facts": {
            "placeable": true, "needs_binding": false, "can_be_bound_to": false,
            "can_run_again": true, "controllable": false, "ends_with": "creator",
            "holds_server": true, "converses": false,
        },
    })
}

/// The declaration, as the server reads it.
#[must_use]
pub fn declaration() -> Value {
    let output = |name: &str, format: &str| {
        json!({
            "name": name, "delivery": "snapshot", "formats": [format],
            "watch": need("observe"),
        })
    };
    let options = json!({
        "url": {"type": "string"}, "shown": {"type": "string"}, "network": {"type": "boolean"},
    });
    json!({
        "name": CREATOR,
        "version": env!("CARGO_PKG_VERSION"),
        "contract": CONTRACT,
        "flavors": [{
            "name": FLAVOR,
            "title": "Browser page",
            "open_need": need("create"),
            "options_schema": object(&options, &[]).to_string(),
            "options_format": FORMAT,
            // Whoever draws only the second gets that one.
            "outputs": [output(PICTURE, JPEG), output(SHARP, PNG)],
            "input": [phux_protocol::v2::terminal::EVENT],
            "input_need": need("input"),
            "size": "pixels",
            "methods": methods().iter().map(method).collect::<Vec<_>>(),
            "facts": {
                "placeable": true, "needs_binding": false, "can_be_bound_to": true,
                "can_run_again": true, "controllable": true, "ends_with": "creator",
                "holds_server": true, "converses": false,
            },
        }, document()],
    })
}

#[cfg(test)]
mod tests {
    use super::{Options, declaration};
    use phux_resource::creator::Declaration;

    #[test]
    fn nobody_says_with_a_page_what_is_run() {
        let read = |said: &str| Options::read(said.as_bytes());
        let url = "a.b".to_owned();
        let page = Options {
            url,
            ..Options::default()
        };
        assert_eq!(read(r#"{"url": "a.b"}"#), Ok(page));
        for said in [
            r#"{"url": "a.b", "browser": "/bin/sh"}"#,
            r#"{"url": "a.b", "browser": ""}"#,
            r#"{"url": "a.b", "args": ["--utility-cmd-prefix=/bin/sh"]}"#,
        ] {
            let why = read(said).err().unwrap_or_default();
            assert!(why.contains("`[defaults] browser`"), "{said}: {why}");
        }
        assert!(read(r#"{"program": "sh"}"#).is_err());
    }

    #[test]
    fn who_lets_a_page_open_reads_what_it_is() {
        let note = |said: &str| Options::read(said.as_bytes()).ok()?.note();
        assert_eq!(note(r#"{"url": "a.b"}"#).as_deref(), Some("a.b"));
        let secret = note(r#"{"url": "https://me:key@a.b/c?key#key"}"#);
        assert_eq!(secret.as_deref(), Some("https://a.b/c…"));
        assert_eq!(note(r#"{"shown": "report"}"#).as_deref(), Some("report"));
        let open = note(r#"{"shown": "report", "network": true}"#);
        assert_eq!(open.as_deref(), Some("with network: report"));
        assert_eq!(note("{}"), None);
        let whole = |said: &str| Options::read(said.as_bytes()).ok()?.whole();
        assert_eq!(whole(r#"{"url": "a.b/c"}"#), None);
        assert_eq!(whole(r#"{"shown": "a?b"}"#), None);
        let all = whole(r#"{"url": "a.b/c?do=it"}"#);
        assert_eq!(all.as_deref(), Some("a.b/c?do=it"));
    }

    #[test]
    fn the_server_would_take_it() -> Result<(), Box<dyn std::error::Error>> {
        let read = Declaration::read(&declaration()).map_err(|faults| format!("{faults:?}"))?;
        assert_eq!(read.declaration.faults(), []);
        Ok(())
    }
}
