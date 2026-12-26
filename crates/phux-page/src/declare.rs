//! What this creator says of itself.

use phux_resource::creator::CONTRACT;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The name it registers under. Names that begin with `phux.` are for what is
/// built into the server.
pub const CREATOR: &str = "sh.phux.page";
/// The one thing it makes.
pub const FLAVOR: &str = "page";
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
    pub url: String,
    /// The browser: `chrome`, `chromium` or a path. Empty: whichever is found.
    pub browser: String,
    /// More arguments for it.
    pub args: Vec<String>,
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

/// The declaration, as the server reads it.
pub(crate) fn declaration() -> Value {
    let output = |name: &str, format: &str| {
        json!({
            "name": name, "delivery": "snapshot", "formats": [format],
            "watch": need("observe"),
        })
    };
    let options = json!({
        "url": {"type": "string"},
        "browser": {"type": "string"},
        "args": {"type": "array", "items": {"type": "string"}},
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
                "can_run_again": true, "controllable": true, "ends_with": "itself",
                "holds_server": true, "converses": false,
            },
        }],
    })
}

#[cfg(test)]
mod tests {
    use super::declaration;
    use phux_resource::creator::Declaration;

    #[test]
    fn the_server_would_take_it() -> Result<(), Box<dyn std::error::Error>> {
        let read = Declaration::read(&declaration()).map_err(|faults| format!("{faults:?}"))?;
        assert_eq!(read.declaration.faults(), []);
        Ok(())
    }
}
