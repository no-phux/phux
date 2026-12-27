//! The document tools: read an `AccessibilityTree` or a `PixelSurface`
//! (`docs/resource-kinds.md`) the way `phux_snapshot` reads a pane. A tree
//! snapshot is the document `phux agent tree snapshot --json` prints; a
//! surface snapshot carries the PNG as MCP image content beside the facts
//! `phux agent surface snapshot --json` prints; a tree wait is
//! `phux agent tree follow --until` with a timeout that is a result, not an
//! error. The input tools (`input`) drive a document as the snapshot shows it.

mod element;
mod input;

pub(crate) mod apps;

use base64::Engine as _;
use phux_client::tree::replies::SurfaceSnapshotDocument;
use phux_client::tree::requests::{DocumentReadRequest, DocumentsRequest, TreeWaitRequest};
use phux_client::tree::{Document, image_size};
use serde_json::{Value, json};

use crate::cli_tools::typed_schema;
use crate::tools::ToolSpec;

/// The key a tool result carries an MCP content block under; `tool_content`
/// moves it into `content` and out of `structuredContent`.
pub(crate) const IMAGE_CONTENT_KEY: &str = "_mcp_image_content";

pub(crate) const WAIT_DEFAULT_SECS: u64 = 60;

/// The document tools, in catalog order: the reads, the input intents,
/// then the element click.
pub(crate) const SPECS: &[ToolSpec] = &[
    ToolSpec::verb("phux_documents", documents_schema),
    ToolSpec::verb("phux_tree_snapshot", tree_snapshot_schema),
    ToolSpec::verb("phux_tree_wait", tree_wait_schema),
    ToolSpec::verb("phux_surface_snapshot", surface_snapshot_schema),
    ToolSpec::verb("phux_document_navigate", input::navigate_schema),
    ToolSpec::verb("phux_document_click", input::click_schema),
    ToolSpec::verb("phux_document_type", input::type_schema),
    ToolSpec::verb("phux_document_key", input::key_schema),
    ToolSpec::verb("phux_document_scroll", input::scroll_schema),
    ToolSpec::verb(element::NAME, element::schema_entry),
];

fn documents_schema() -> Value {
    typed_schema::<DocumentsRequest>(
        "phux_documents",
        "List the live document resources: accessibility trees (JSON) and pixel surfaces (PNG), each with its id, kind, parent pane, name, and `producer` (`connected`, or `gone` once the process feeding it disconnected; the last frame stays readable). Read them with phux_tree_snapshot, phux_tree_wait, or phux_surface_snapshot. Read-only.",
    )
}

fn tree_snapshot_schema() -> Value {
    typed_schema::<DocumentReadRequest>(
        "phux_tree_snapshot",
        "Read an accessibility tree's newest JSON document and its `seq`; `seq` 0 with a null document means nothing is published yet. Reads through an attach, which the kind table counts as a binding, so it is not annotated read-only; the document `phux agent tree snapshot --json` prints.",
    )
}

fn tree_wait_schema() -> Value {
    typed_schema::<TreeWaitRequest>(
        "phux_tree_wait",
        "Wait until an accessibility tree's document contains `until` (plain substring of the JSON text), as `phux agent tree follow --until`. Returns `outcome` matched with that document, closed when the tree ended first, or timed_out; a timeout is a result, not a tool error. Bounded: `timeout_secs` defaults to 60, at most 3600. Reads through an attach, which the kind table counts as a binding, so it is not annotated read-only.",
    )
}

fn surface_snapshot_schema() -> Value {
    typed_schema::<DocumentReadRequest>(
        "phux_surface_snapshot",
        "Read a pixel surface's newest image. The PNG is returned as MCP image content; the structured result carries `seq`, byte count, `width`, and `height` (null before the first publish). Reads through an attach, which the kind table counts as a binding, so it is not annotated read-only; the facts `phux agent surface snapshot --json` prints.",
    )
}

/// The surface facts, plus the frame (PNG or JPEG) as an MCP image block
/// when there is one.
pub(crate) fn surface_json(document: &Document) -> Value {
    let mut doc = json!(SurfaceSnapshotDocument::new(document, None));
    if let Ok((format, _, _)) = image_size(&document.bytes) {
        doc[IMAGE_CONTENT_KEY] = json!({
            "type": "image",
            "data": base64::engine::general_purpose::STANDARD.encode(&document.bytes),
            "mimeType": format.mime(),
        });
    }
    doc
}

#[cfg(test)]
mod tests {
    use phux_client::agent::document::V1;
    use phux_client::app::{DocumentListDocument, ListedDocument};
    use phux_client::tree::replies::TreeWaitDocument;

    use super::*;

    #[test]
    fn a_jpeg_frame_is_labelled_jpeg() {
        let bytes = include_bytes!("../../phux-core/testdata/baseline-5x3.jpg").to_vec();
        let doc = surface_json(&Document {
            seq: 2,
            bytes,
            content_type: None,
        });
        assert_eq!(
            (doc["format"].as_str(), doc["width"].as_u64()),
            (Some("jpeg"), Some(5))
        );
        assert_eq!(doc[IMAGE_CONTENT_KEY]["mimeType"], "image/jpeg");
    }

    /// Arguments outside a request struct's schema are refused by a message
    /// that names the argument.
    #[tokio::test]
    async fn typed_arguments_are_refused_naming_the_argument() {
        for (tool, args, named) in [
            ("phux_documents", json!({ "x": 1 }), "`x`"),
            ("phux_surface_snapshot", json!({}), "`target`"),
            (
                "phux_tree_wait",
                json!({ "target": "@1", "until": "" }),
                "`until` must be a string of 1 to 4096 bytes",
            ),
            (
                "phux_tree_wait",
                json!({ "target": "@1", "until": "x", "timeout_secs": 0 }),
                "`timeout_secs` must be an integer from 1 to 3600",
            ),
            (
                "phux_document_click",
                json!({ "target": "@1", "x": -1, "y": 0 }),
                "`x`",
            ),
            (
                "phux_document_key",
                json!({ "target": "@1", "key": "F13" }),
                "`key` must be one of: Enter, Tab",
            ),
            (
                "phux_document_scroll",
                json!({ "target": "@1", "dx": 0, "dy": 2_147_483_648_i64 }),
                "`dy`",
            ),
            (
                "phux_click_element",
                json!({ "target": "@1", "name": "Save", "role": 1 }),
                "`role`",
            ),
            (
                "phux_app_open",
                json!({ "name": "x", "extra": 1 }),
                "`extra`",
            ),
            ("phux_app_close", json!({ "pane": "@1" }), "`confirm`"),
        ] {
            let result = crate::tools::call_registered(tool, &args).await;
            assert!(
                matches!(&result, Err(err) if err.0.contains(named)),
                "{tool} {args}: {result:?}"
            );
        }
    }

    #[test]
    fn the_documents_match_their_published_schemas() {
        let listed = |kind, control| ListedDocument {
            id: "@8".into(),
            kind,
            parent: Some("@7".into()),
            name: Some("page".into()),
            producer: Some("connected"),
            control,
        };
        let documents = vec![
            listed("accessibility_tree", None),
            listed("pixel_surface", Some("page")),
            listed("document", None),
        ];
        let listing = json!(DocumentListDocument {
            schema_version: V1,
            documents: documents.clone(),
            unreachable: &["edge: connection refused".into()],
        });
        crate::contract_tests::validate_output("phux_documents", &listing);
        let opened = crate::contracts::result_document(json!(phux_client::app::AppOpenDocument {
            schema_version: V1,
            terminal_id: 7,
            satellite: None,
            replayed: false,
            pane: "@7".into(),
            documents,
        }));
        assert_eq!(opened["resource_id"], "@7");
        crate::contract_tests::validate_output("phux_app_open", &opened);
        let closed = json!(TreeWaitDocument::unmatched("closed"));
        crate::contract_tests::validate_output("phux_tree_wait", &closed);
    }
}
