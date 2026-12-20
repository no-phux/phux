//! The arguments of the document MCP tools, declared once.
//!
//! `phux_documents`, the tree and surface reads, the five `phux_document_*`
//! input intents and `phux_click_element` publish each struct's JSON Schema
//! as their `inputSchema` and deserialize the call's arguments into it.
//! Field docs are the property descriptions; a free string gets the bounds
//! every tool takes (1..=4096 bytes) unless it declares its own.

use phux_protocol::wire::frame::MAX_DOCUMENT_INPUT_TEXT;
use schemars::JsonSchema;
use serde::Deserialize;

use super::DocumentKey;

/// `phux_documents`: list the live document resources.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DocumentsRequest {
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// `phux_tree_snapshot` and `phux_surface_snapshot`: read one document.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DocumentReadRequest {
    /// The document resource, by the `@N` id `phux_documents` lists.
    pub target: String,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// `phux_tree_wait`: wait until a tree's document contains `until`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TreeWaitRequest {
    /// The document resource, by the `@N` id `phux_documents` lists.
    pub target: String,
    /// The text to wait for: a plain substring of the document's JSON text.
    pub until: String,
    /// Give up after this many seconds. Default 60; bounded to 1..=3600.
    #[schemars(range(min = 1, max = 3600))]
    pub timeout_secs: Option<u64>,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// `phux_document_navigate`: load a URL in a mirrored browser page.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NavigateRequest {
    /// The URL to load.
    #[schemars(length(min = 1, max = MAX_DOCUMENT_INPUT_TEXT))]
    pub url: String,
    /// The document resource (its surface or tree), by the `@N` id `phux_documents` lists.
    pub target: String,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// `phux_document_click`: click a point of a document's surface image.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClickRequest {
    /// Pixels from the image's left edge.
    #[schemars(range(max = u32::MAX))]
    pub x: u32,
    /// Pixels from the image's top edge.
    #[schemars(range(max = u32::MAX))]
    pub y: u32,
    /// The document resource (its surface or tree), by the `@N` id `phux_documents` lists.
    pub target: String,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// `phux_document_type`: insert text at a document's focus.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TypeRequest {
    /// The text to insert.
    #[schemars(length(min = 1, max = MAX_DOCUMENT_INPUT_TEXT))]
    pub text: String,
    /// The document resource (its surface or tree), by the `@N` id `phux_documents` lists.
    pub target: String,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// `phux_document_key`: press and release one named key.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeyRequest {
    /// The key to press.
    #[schemars(extend("enum" = DocumentKey::ALL.map(DocumentKey::name)))]
    pub key: String,
    /// The document resource (its surface or tree), by the `@N` id `phux_documents` lists.
    pub target: String,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// `phux_document_scroll`: scroll a document by a delta in image pixels.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScrollRequest {
    /// Horizontal pixels; positive scrolls right.
    #[schemars(range(min = i32::MIN, max = i32::MAX))]
    pub dx: i32,
    /// Vertical pixels; positive scrolls down.
    #[schemars(range(min = i32::MIN, max = i32::MAX))]
    pub dy: i32,
    /// The document resource (its surface or tree), by the `@N` id `phux_documents` lists.
    pub target: String,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// `phux_click_element`: click one node of an accessibility tree.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClickElementRequest {
    /// The accessibility tree, by the `@N` id `phux_documents` lists.
    pub target: String,
    /// The node's `id`.
    #[schemars(length(min = 1, max = MAX_DOCUMENT_INPUT_TEXT))]
    pub node: Option<String>,
    /// The node's name.
    #[schemars(length(min = 1, max = MAX_DOCUMENT_INPUT_TEXT))]
    pub name: Option<String>,
    /// With `name`, only nodes of this role (`AXButton`, `push button`, `button`).
    #[schemars(length(min = 1, max = MAX_DOCUMENT_INPUT_TEXT))]
    pub role: Option<String>,
    /// Click the centre on the window surface, skipping the producer's action.
    pub pixel: Option<bool>,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}
