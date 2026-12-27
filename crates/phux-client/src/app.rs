//! Programs with windows: what the MCP tools `phux_app_open`, `phux_app_close`
//! and `phux_documents` take and answer.

use phux_protocol::wire::frame::ControlClass;
use phux_protocol::wire::info::ResourceInfo;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};

use crate::agent::document::V1;
use crate::selector::format_terminal_id;

/// `phux_app_open`'s arguments.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AppOpenRequest {
    /// A command on Linux, a program on a Mac, or with `browser` the browser (`chrome`, `chromium`,
    /// or a path).
    pub name: String,
    /// Open a web page in the browser `name`, with a fresh profile; implied by `url`.
    pub browser: Option<bool>,
    /// The page the browser opens. Default about:blank.
    pub url: Option<String>,
    /// Keep it off the person's screen. On Linux it always is.
    pub headless: Option<bool>,
    /// Existing pane beside which to place it.
    pub target: Option<String>,
    /// Run it on this satellite (a name from `phux host ls --role satellite`).
    pub satellite: Option<String>,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// `phux_app_close`'s arguments.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AppCloseRequest {
    /// The app's pane, as `phux_app_open` returned it.
    pub pane: String,
    /// Required explicit destructive-operation confirmation.
    #[schemars(extend("const" = true))]
    pub confirm: bool,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// One document as `phux_documents` lists it.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ListedDocument {
    /// Its resource id (`@N`).
    pub id: String,
    /// Its resource kind.
    #[schemars(schema_with = "document_kind")]
    pub kind: &'static str,
    /// The pane it sits under.
    pub parent: Option<String>,
    /// Its name.
    pub name: Option<String>,
    /// `connected`, or `gone` once the process feeding it disconnected.
    #[schemars(schema_with = "producer")]
    pub producer: Option<&'static str>,
    /// What input to it controls: `page`, `window` or `display`.
    #[schemars(schema_with = "control")]
    pub control: Option<&'static str>,
}

impl From<&ResourceInfo> for ListedDocument {
    fn from(info: &ResourceInfo) -> Self {
        Self {
            id: format_terminal_id(&info.id),
            kind: crate::resource::kind_name(info.kind),
            parent: info.parent.as_ref().map(format_terminal_id),
            name: info.title.clone(),
            producer: crate::resource::producer_name(info),
            control: info.control.map(ControlClass::name),
        }
    }
}

fn document_kind(_: &mut SchemaGenerator) -> Schema {
    json_schema!({ "type": "string", "enum": ["accessibility_tree", "pixel_surface", "document"] })
}

fn producer(_: &mut SchemaGenerator) -> Schema {
    json_schema!({ "type": ["string", "null"], "enum": ["connected", "gone", null] })
}

fn control(_: &mut SchemaGenerator) -> Schema {
    json_schema!({ "type": ["string", "null"], "enum": ["page", "window", "display", null] })
}

/// `phux_documents`: the live document resources.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DocumentListDocument<'a> {
    /// Document version.
    pub schema_version: V1,
    /// One entry per document.
    pub documents: Vec<ListedDocument>,
    /// Notices for hosts that did not answer, whose documents are missing.
    pub unreachable: &'a [String],
}

/// Whether `info` is a document resource: a tree, a surface or a typed document.
#[must_use]
pub const fn is_document(info: &ResourceInfo) -> bool {
    info.kind.is_document()
}
