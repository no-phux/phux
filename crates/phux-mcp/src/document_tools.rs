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

use std::time::Duration;

use base64::Engine as _;
use phux_client::agent::document::V1;
use phux_client::app::{DocumentListDocument, ListedDocument};
use phux_client::attach::connection::Connection;
use phux_client::tree::replies::{SurfaceSnapshotDocument, TreeSnapshotDocument, TreeWaitDocument};
use phux_client::tree::requests::{DocumentReadRequest, DocumentsRequest, TreeWaitRequest};
use phux_client::tree::{self, Document, FollowEnd, TreeError, image_size};
use phux_protocol::ids::ResourceId;
use serde_json::{Value, json};

use crate::cli_tools::{typed_args, typed_schema};
use crate::tools::{ToolError, ToolFuture, ToolSpec, socket_arg};

/// The key a tool result carries an MCP content block under; `tool_content`
/// moves it into `content` and out of `structuredContent`.
pub(crate) const IMAGE_CONTENT_KEY: &str = "_mcp_image_content";

const SCHEMA_VERSION: u8 = 1;
pub(crate) const WAIT_DEFAULT_SECS: u64 = 60;

/// The document tools, in catalog order: the reads, the input intents,
/// then the element click.
pub(crate) const SPECS: &[ToolSpec] = &[
    ToolSpec::in_process("phux_documents", documents_schema, |args| {
        Box::pin(documents(args))
    }),
    ToolSpec::in_process("phux_tree_snapshot", tree_snapshot_schema, |args| {
        Box::pin(tree_snapshot(args))
    }),
    ToolSpec::in_process("phux_tree_wait", tree_wait_schema, |args| {
        Box::pin(tree_wait(args))
    }),
    ToolSpec::in_process("phux_surface_snapshot", surface_snapshot_schema, |args| {
        Box::pin(surface_snapshot(args))
    }),
    ToolSpec::by_name(
        "phux_document_navigate",
        input::navigate_schema,
        boxed_input,
    ),
    ToolSpec::by_name("phux_document_click", input::click_schema, boxed_input),
    ToolSpec::by_name("phux_document_type", input::type_schema, boxed_input),
    ToolSpec::by_name("phux_document_key", input::key_schema, boxed_input),
    ToolSpec::by_name("phux_document_scroll", input::scroll_schema, boxed_input),
    ToolSpec::in_process(element::NAME, element::schema_entry, |args| {
        Box::pin(element::call(args))
    }),
];

/// [`input::call`], boxed for the registry.
fn boxed_input<'a>(name: &'static str, args: &'a Value) -> ToolFuture<'a> {
    Box::pin(input::call(name, args))
}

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

async fn tree_snapshot(args: &Value) -> Result<Value, ToolError> {
    typed_args::<DocumentReadRequest>(args)?;
    let (mut conn, id) = connect(args).await?;
    let document = tree::snapshot(&mut conn, &id)
        .await
        .map_err(|err| tree_error(&err))?;
    Ok(json!(TreeSnapshotDocument::from(&document)))
}

async fn surface_snapshot(args: &Value) -> Result<Value, ToolError> {
    typed_args::<DocumentReadRequest>(args)?;
    let (mut conn, id) = connect(args).await?;
    let document = tree::snapshot(&mut conn, &id)
        .await
        .map_err(|err| tree_error(&err))?;
    Ok(surface_json(&document))
}

async fn documents(args: &Value) -> Result<Value, ToolError> {
    typed_args::<DocumentsRequest>(args)?;
    let (snapshot, degradation) = phux_client::state::get_state(&socket_arg(args)?)
        .await?
        .into_parts();
    Ok(json!(DocumentListDocument {
        schema_version: V1,
        documents: snapshot
            .resources
            .iter()
            .filter(|info| phux_client::app::is_document(info))
            .map(ListedDocument::from)
            .collect(),
        unreachable: degradation.notices(),
    }))
}

async fn tree_wait(args: &Value) -> Result<Value, ToolError> {
    let TreeWaitRequest {
        until,
        timeout_secs,
        ..
    } = typed_args(args)?;
    let secs = timeout_secs.unwrap_or(WAIT_DEFAULT_SECS);
    let (mut conn, id) = connect(args).await?;
    let mut matched = None;
    let follow = tree::follow(&mut conn, &id, |document: Document| {
        let hit = String::from_utf8_lossy(&document.bytes).contains(&until);
        if hit {
            matched = Some(document);
        }
        !hit
    });
    let end = match tokio::time::timeout(Duration::from_secs(secs), follow).await {
        Ok(end) => end.map_err(|err| tree_error(&err))?,
        Err(_) => return Ok(json!(TreeWaitDocument::unmatched("timed_out"))),
    };
    match (matched, end) {
        (Some(document), _) => Ok(json!(TreeWaitDocument::matched(&document))),
        (None, FollowEnd::Closed) => Ok(json!(TreeWaitDocument::unmatched("closed"))),
        (None, end) => {
            let why = match end {
                FollowEnd::Stopped => "it was stopped",
                FollowEnd::Closed => "it closed",
                FollowEnd::Disconnected => "the connection went away",
            };
            Err(ToolError::new(format!(
                "the tree ended ({why}) before a document matched"
            )))
        }
    }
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

async fn connect(args: &Value) -> Result<(Connection, ResourceId), ToolError> {
    let (socket, id) = crate::resource_tools::target(args).await?;
    Ok((Connection::connect(&socket).await?, id))
}

fn tree_error(err: &TreeError) -> ToolError {
    ToolError::new(err.to_string())
}

#[cfg(test)]
mod kind_dispatch_tests;

#[cfg(test)]
mod tests {
    use phux_client::tree::Kind;
    use phux_server_testkit::{
        SOCKET_CONNECT_DEADLINE, join_after_shutdown, run_local, spawn_server_with, wait_for_socket,
    };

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

    /// A 1x1 PNG.
    const PNG: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, 0x49, 0x48, 0x44, 0x52, 0,
        0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1f, 0x15, 0xc4, 0x89, 0, 0, 0, 0x0d, 0x49, 0x44,
        0x41, 0x54, 0x78, 0x9c, 0x63, 0x60, 0, 0, 0, 2, 0, 1, 0xe5, 0x27, 0xde, 0xfc, 0, 0, 0, 0,
        0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];

    async fn invoke(name: &str, socket: &std::path::Path, mut args: Value) -> Value {
        args["socket"] = json!(socket);
        let mut result = crate::tools::call_registered(name, &args)
            .await
            .expect(name);
        let image = result.as_object_mut().unwrap().remove(IMAGE_CONTENT_KEY);
        crate::contract_tests::validate_output(name, &result);
        if let Some(image) = image {
            result[IMAGE_CONTENT_KEY] = image;
        }
        result
    }

    /// Arguments outside a request struct's schema are refused before
    /// dialing, by a message that names the argument.
    #[tokio::test]
    async fn typed_arguments_are_refused_naming_the_argument() {
        for (tool, mut args, named) in [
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
            args["socket"] = json!("/nonexistent/phux-mcp-document-tools.sock");
            let result = crate::tools::call_registered(tool, &args).await;
            assert!(
                matches!(&result, Err(err) if err.0.contains(named) && !err.0.contains("no server")),
                "{tool} {args}: {result:?}"
            );
        }
    }

    /// The replies the live tests below do not reach still match their
    /// published schemas.
    #[test]
    fn unreached_replies_match_their_published_schemas() {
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

    #[test]
    fn documents_read_back_as_json_image_content_and_a_bounded_wait() {
        run_local(async {
            let dir = tempfile::tempdir().unwrap();
            let socket = dir.path().join("docs.sock");
            let (shutdown, server) = spawn_server_with(socket.clone(), Some("main"), |_| {});
            drop(wait_for_socket(&socket, SOCKET_CONNECT_DEADLINE).await);
            let view = phux_client::state::get_state(&socket).await.unwrap();
            let pane = phux_client::resource::terminals(&view.into_snapshot_ignoring_degradation())
                .next()
                .unwrap()
                .id
                .clone();
            let mut producer = Connection::connect(&socket).await.unwrap();
            let tree_id = tree::open_kind(&mut producer, Kind::Tree, &pane, "smoke", None)
                .await
                .unwrap()
                .resource;
            let surface_id = tree::open_kind(&mut producer, Kind::Surface, &pane, "smoke", None)
                .await
                .unwrap()
                .resource;
            tree::publish(&mut producer, &tree_id, br#"{"title":"hello"}"#.to_vec())
                .await
                .unwrap();
            tree::publish(&mut producer, &surface_id, PNG.to_vec())
                .await
                .unwrap();
            let tree_target =
                json!({ "target": phux_client::selector::format_terminal_id(&tree_id) });
            let surface_target =
                json!({ "target": phux_client::selector::format_terminal_id(&surface_id) });

            let listed = invoke("phux_documents", &socket, json!({})).await;
            let kinds: Vec<&str> = listed["documents"]
                .as_array()
                .unwrap()
                .iter()
                .map(|doc| doc["kind"].as_str().unwrap())
                .collect();
            assert_eq!(kinds, ["accessibility_tree", "pixel_surface"], "{listed}");
            assert_eq!(listed["documents"][0]["producer"], "connected", "{listed}");

            let snap = invoke("phux_tree_snapshot", &socket, tree_target.clone()).await;
            assert_eq!(snap["document"], json!({ "title": "hello" }));

            let surface = invoke("phux_surface_snapshot", &socket, surface_target).await;
            assert_eq!(
                (surface["width"].clone(), surface["height"].clone()),
                (json!(1), json!(1))
            );
            let image = &surface[IMAGE_CONTENT_KEY];
            assert_eq!(image["type"], "image");
            assert_eq!(image["mimeType"], "image/png");
            let decoded = base64::engine::general_purpose::STANDARD
                .decode(image["data"].as_str().unwrap())
                .unwrap();
            assert_eq!(decoded, PNG);
            let content = crate::tool_content(&surface, false);
            assert_eq!(content["content"][1], *image);
            assert!(
                content["structuredContent"]
                    .get(IMAGE_CONTENT_KEY)
                    .is_none()
            );
            assert!(
                !content["content"][0]["text"]
                    .as_str()
                    .unwrap()
                    .contains("image/png")
            );

            let mut wait = tree_target.clone();
            wait["until"] = json!("hello");
            let hit = invoke("phux_tree_wait", &socket, wait.clone()).await;
            assert_eq!(hit["outcome"], "matched");
            assert_eq!(hit["document"]["title"], "hello");
            wait["until"] = json!("never-there");
            wait["timeout_secs"] = json!(1);
            let miss = invoke("phux_tree_wait", &socket, wait).await;
            assert_eq!(miss["outcome"], "timed_out");

            drop(producer);
            join_after_shutdown(shutdown, server).await;
        });
    }
}
