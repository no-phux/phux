//! The document input tools: one typed intent per tool, sent to a
//! document's producer with `SEND_DOCUMENT_INPUT`, as `phux agent page
//! navigate|click|type|key|scroll` sends it. One tool per intent keeps each
//! schema flat and lets a client approve "type" without approving "navigate".

use phux_client::tree::requests::{
    ClickRequest, KeyRequest, NavigateRequest, ScrollRequest, TypeRequest,
};
use schemars::JsonSchema;
use serde_json::Value;

use crate::cli_tools::typed_schema;

const LOOP: &str = "Loop: phux_documents to find the surface and its `control`, phux_surface_snapshot to see it, act, then snapshot again to confirm.";
const AUTHORITY: &str = "Needs a document whose `control` (from phux_documents) is page, window or display, and the owner socket or an `input@<control>` grant. Not read-only, and destructive: input can do anything the page or desktop allows.";

/// One input tool's entry: the request `T`'s arguments and the shared
/// loop and authority guidance.
fn entry<T: JsonSchema>(name: &str, what: &str) -> Value {
    typed_schema::<T>(
        name,
        &format!("{what} {LOOP} {AUTHORITY} Returns `sent` with the document id."),
    )
}

pub(super) fn navigate_schema() -> Value {
    entry::<NavigateRequest>(
        "phux_document_navigate",
        "Load a URL in a mirrored browser page (`control` page), as `phux agent page navigate`.",
    )
}

pub(super) fn click_schema() -> Value {
    entry::<ClickRequest>(
        "phux_document_click",
        "Click a document at a point of its surface image, in that image's pixels: read `x` and `y` off the PNG phux_surface_snapshot returns. As `phux agent page click`.",
    )
}

pub(super) fn type_schema() -> Value {
    entry::<TypeRequest>(
        "phux_document_type",
        "Insert text at the document's focus (click a field first), as `phux agent page type`.",
    )
}

pub(super) fn key_schema() -> Value {
    entry::<KeyRequest>(
        "phux_document_key",
        "Press and release one named key in the document, as `phux agent page key`.",
    )
}

pub(super) fn scroll_schema() -> Value {
    entry::<ScrollRequest>(
        "phux_document_scroll",
        "Scroll the document by a delta in surface image pixels, as `phux agent page scroll`.",
    )
}
