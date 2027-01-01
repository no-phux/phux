//! What this creator says of itself.

use phux_protocol::v2::host::TEXT;
use phux_protocol::v2::host::open::WRITE;
use phux_resource::creator::CONTRACT;
use serde_json::{Value, json};

/// The name it registers under. Names that begin with `phux.` are for what is
/// built into the server.
pub const CREATOR: &str = "sh.phux.document";
/// A text or a picture that somebody gave.
pub const FLAVOR: &str = "document";
/// What a document may be.
pub const FORMATS: [&str; 7] = [
    "text/markdown",
    "text/plain",
    "application/json",
    "image/png",
    "image/jpeg",
    "image/gif",
    "image/webp",
];
/// What it shows.
pub(crate) const CONTENT: &str = "content";

fn object(properties: &Value, required: &[&str]) -> String {
    let schema = json!({
        "type": "object", "properties": properties, "required": required,
        "additionalProperties": false,
    });
    schema.to_string()
}

/// The declaration, as the server reads it. A document reaches nothing, so it
/// takes no more than any other block.
#[must_use]
pub fn declaration() -> Value {
    let row = json!({"type": "integer", "minimum": 0});
    let text = object(&json!({"up": row, "then": row}), &["up", "then"]);
    json!({
        "name": CREATOR,
        "version": env!("CARGO_PKG_VERSION"),
        "contract": CONTRACT,
        "flavors": [{
            "name": FLAVOR,
            "title": "Document",
            "options_schema": object(&json!({"name": {"type": "string"}}), &[]),
            "options_format": "application/json",
            "outputs": [{
                "name": CONTENT, "delivery": "snapshot", "formats": FORMATS,
                "watch": {"verbs": ["observe"]},
            }],
            "methods": [{
                "name": WRITE, "effect": "write", "need": {"verbs": ["input"]},
                "repeat": "safe", "timeout_ms": 30_000,
            }, {
                "name": TEXT, "effect": "read", "need": {"verbs": ["observe"]},
                "args_schema": text, "repeat": "safe", "timeout_ms": 30_000,
            }],
            "facts": {
                "placeable": true, "needs_binding": false, "can_be_bound_to": false,
                "can_run_again": true, "controllable": false, "ends_with": "creator",
                "holds_server": true, "converses": false,
            },
        }],
    })
}

#[cfg(test)]
mod tests {
    use phux_resource::creator::Declaration;

    #[test]
    fn the_server_would_take_it() -> Result<(), Box<dyn std::error::Error>> {
        let said = super::declaration();
        let read = Declaration::read(&said).map_err(|faults| format!("{faults:?}"))?;
        assert_eq!(read.declaration.faults(), []);
        Ok(())
    }
}
