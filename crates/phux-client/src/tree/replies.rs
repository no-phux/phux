//! The documents `phux agent tree|surface|page ... --json` prints and the
//! document MCP tools return. Each type's JSON Schema is that tool's
//! published output schema, so the two cannot drift.

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::Serialize;
use serde_json::Value;

use super::element::{Clicked, Element};
use super::{Document, image_size};
use crate::agent::document::V1;
use crate::selector::format_terminal_id;

/// `phux agent tree snapshot --json` and `phux_tree_snapshot`: a tree's
/// newest JSON document.
#[derive(Debug, Serialize, JsonSchema)]
pub struct TreeSnapshotDocument {
    /// Document version.
    pub schema_version: V1,
    /// The document's stream sequence; 0 before the first publish.
    pub seq: u64,
    /// The tree's JSON document; null before the first publish.
    pub document: Value,
}

impl From<&Document> for TreeSnapshotDocument {
    fn from(document: &Document) -> Self {
        Self {
            schema_version: V1,
            seq: document.seq,
            document: serde_json::from_slice(&document.bytes).unwrap_or(Value::Null),
        }
    }
}

/// `phux_tree_wait`: how the wait ended, with the matching document.
#[derive(Debug, Serialize, JsonSchema)]
pub struct TreeWaitDocument {
    /// Document version.
    pub schema_version: V1,
    /// The matching document's stream sequence, when `outcome` is matched.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "u64")]
    pub seq: Option<u64>,
    /// The matching document, when `outcome` is matched.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document: Option<Value>,
    /// `matched`, `closed` (the tree ended first) or `timed_out`.
    #[schemars(schema_with = "wait_outcome")]
    pub outcome: &'static str,
}

impl TreeWaitDocument {
    /// A wait that saw `document` match.
    #[must_use]
    pub fn matched(document: &Document) -> Self {
        let TreeSnapshotDocument { seq, document, .. } = document.into();
        Self {
            schema_version: V1,
            seq: Some(seq),
            document: Some(document),
            outcome: "matched",
        }
    }

    /// A wait that ended with no match: `closed` or `timed_out`.
    #[must_use]
    pub const fn unmatched(outcome: &'static str) -> Self {
        Self {
            schema_version: V1,
            seq: None,
            document: None,
            outcome,
        }
    }
}

fn wait_outcome(_: &mut SchemaGenerator) -> Schema {
    json_schema!({ "type": "string", "enum": ["matched", "closed", "timed_out"] })
}

/// `phux agent surface|doc snapshot --json` and `phux_surface_snapshot`:
/// the facts about a document's bytes, which go to a file, stdout, or an
/// MCP image block.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SurfaceSnapshotDocument {
    /// Document version.
    pub schema_version: V1,
    /// The document's stream sequence; 0 before the first publish.
    pub seq: u64,
    /// The document's length in bytes.
    pub bytes: usize,
    /// The image format; null when the bytes are not a PNG or JPEG.
    #[schemars(schema_with = "image_format")]
    pub format: Option<&'static str>,
    /// The image width in pixels.
    pub width: Option<u32>,
    /// The image height in pixels.
    pub height: Option<u32>,
    /// A typed document's content type; null for a surface.
    pub content_type: Option<String>,
    /// The file `--out` wrote the bytes to; null otherwise.
    pub out: Option<String>,
}

impl SurfaceSnapshotDocument {
    /// The facts about `document`, written to `out` when it is `Some`.
    #[must_use]
    pub fn new(document: &Document, out: Option<String>) -> Self {
        let size = image_size(&document.bytes).ok();
        Self {
            schema_version: V1,
            seq: document.seq,
            bytes: document.bytes.len(),
            format: size.map(|(format, _, _)| format.name()),
            width: size.map(|(_, width, _)| width),
            height: size.map(|(_, _, height)| height),
            content_type: document.content_type.clone(),
            out,
        }
    }
}

fn image_format(_: &mut SchemaGenerator) -> Schema {
    json_schema!({ "type": ["string", "null"], "enum": ["png", "jpeg", null] })
}

/// `phux agent page navigate|click|type|key|scroll --json` and the
/// `phux_document_*` input tools: the intent reached the document.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DocumentSentDocument {
    /// Document version.
    pub schema_version: V1,
    /// The document the intent was sent to.
    pub sent: String,
}

impl DocumentSentDocument {
    /// The document for an intent sent to `resource`.
    #[must_use]
    pub fn new(resource: &phux_protocol::ids::ResourceId) -> Self {
        Self {
            schema_version: V1,
            sent: format_terminal_id(resource),
        }
    }
}

/// `phux agent tree click --json` and `phux_click_element`: the node
/// clicked, and how.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ElementClickedDocument {
    /// Document version.
    pub schema_version: V1,
    /// The id of the node clicked.
    pub node: String,
    /// Its role.
    pub role: String,
    /// Its name.
    pub name: String,
    /// semantic when the tree's producer was asked to press the node; pixel
    /// when its centre was clicked on the window surface.
    #[schemars(schema_with = "click_path")]
    pub path: &'static str,
    /// On the pixel path, the surface clicked.
    pub surface: Option<String>,
    /// On the pixel path, the frame pixel x, y.
    pub pixel: Option<[u32; 2]>,
}

impl ElementClickedDocument {
    /// The document for `node`, clicked `how`.
    #[must_use]
    pub fn new(node: Element, how: &Clicked) -> Self {
        let (path, surface, pixel) = match how {
            Clicked::Semantic => ("semantic", None, None),
            Clicked::Pixel { surface, x, y } => {
                ("pixel", Some(format_terminal_id(surface)), Some([*x, *y]))
            }
        };
        Self {
            schema_version: V1,
            node: node.id,
            role: node.role,
            name: node.name,
            path,
            surface,
            pixel,
        }
    }
}

fn click_path(_: &mut SchemaGenerator) -> Schema {
    json_schema!({ "type": "string", "enum": ["semantic", "pixel"] })
}

#[cfg(test)]
mod tests {
    use phux_protocol::ids::ResourceId;

    use super::*;

    /// Each document prints the keys, in the order, its `json!` literal did.
    #[test]
    fn documents_keep_their_keys_in_order() -> serde_json::Result<()> {
        let tree = Document {
            seq: 3,
            bytes: br#"{"title":"hi"}"#.to_vec(),
            content_type: None,
        };
        let empty = Document {
            seq: 0,
            bytes: Vec::new(),
            content_type: Some("text/plain".into()),
        };
        let element = |id: &str| Element {
            id: id.into(),
            role: "AXButton".into(),
            name: "Save".into(),
            frame: None,
            window: None,
        };
        let pixel = Clicked::Pixel {
            surface: ResourceId::local(4),
            x: 10,
            y: 20,
        };
        for (document, want) in [
            (
                serde_json::to_string(&TreeSnapshotDocument::from(&tree))?,
                r#"{"schema_version":1,"seq":3,"document":{"title":"hi"}}"#,
            ),
            (
                serde_json::to_string(&TreeSnapshotDocument::from(&empty))?,
                r#"{"schema_version":1,"seq":0,"document":null}"#,
            ),
            (
                serde_json::to_string(&TreeWaitDocument::matched(&tree))?,
                r#"{"schema_version":1,"seq":3,"document":{"title":"hi"},"outcome":"matched"}"#,
            ),
            (
                serde_json::to_string(&TreeWaitDocument::unmatched("closed"))?,
                r#"{"schema_version":1,"outcome":"closed"}"#,
            ),
            (
                serde_json::to_string(&SurfaceSnapshotDocument::new(&empty, Some("f".into())))?,
                r#"{"schema_version":1,"seq":0,"bytes":0,"format":null,"width":null,"height":null,"content_type":"text/plain","out":"f"}"#,
            ),
            (
                serde_json::to_string(&DocumentSentDocument::new(&ResourceId::local(4)))?,
                r#"{"schema_version":1,"sent":"@4"}"#,
            ),
            (
                serde_json::to_string(&ElementClickedDocument::new(
                    element("0.1"),
                    &Clicked::Semantic,
                ))?,
                r#"{"schema_version":1,"node":"0.1","role":"AXButton","name":"Save","path":"semantic","surface":null,"pixel":null}"#,
            ),
            (
                serde_json::to_string(&ElementClickedDocument::new(element("0.2"), &pixel))?,
                r#"{"schema_version":1,"node":"0.2","role":"AXButton","name":"Save","path":"pixel","surface":"@4","pixel":[10,20]}"#,
            ),
        ] {
            assert_eq!(document, want);
        }
        Ok(())
    }
}
