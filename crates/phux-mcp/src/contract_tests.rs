//! JSON Schema and structured-content contract checks.
use serde_json::{Value, json};
pub(crate) fn validate_output(name: &str, value: &Value) {
    let catalog = crate::tools::catalog();
    let tool = catalog
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == name)
        .unwrap();
    let validator = jsonschema::validator_for(&tool["outputSchema"]).unwrap();
    let errors: Vec<String> = validator
        .iter_errors(value)
        .map(|error| error.to_string())
        .collect();
    assert!(errors.is_empty(), "{name}: {errors:?}; document={value}");
}
#[test]
fn every_tool_publishes_valid_input_and_output_schemas() {
    let catalog = crate::tools::catalog();
    let outputs = crate::contracts::output_schemas();
    assert_eq!(
        catalog.as_array().unwrap().len(),
        outputs.as_object().unwrap().len()
    );
    for tool in catalog.as_array().unwrap() {
        for key in ["inputSchema", "outputSchema"] {
            assert_eq!(tool[key]["type"], "object", "{} {key}", tool["name"]);
            jsonschema::validator_for(&tool[key])
                .unwrap_or_else(|error| panic!("{} {key}: {error}", tool["name"]));
        }
    }
}
#[test]
fn exact_id_alias_satisfies_schema_without_selector_and_rejects_ambiguity() {
    let catalog = crate::tools::catalog();
    for tool in catalog.as_array().unwrap() {
        if tool["inputSchema"]["properties"].get("target").is_none() {
            continue;
        }
        if tool["name"] == "phux_agent_questions" {
            // This target is already exact and has its own local-or-durable grammar.
            assert!(
                tool["inputSchema"]["properties"]
                    .get("resource_id")
                    .is_none()
            );
            continue;
        }
        assert!(
            tool["inputSchema"]["properties"]
                .get("resource_id")
                .is_some(),
            "{} is missing the exact ID alias",
            tool["name"]
        );
    }
    let tool = catalog
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "phux_paste")
        .unwrap();
    let validator = jsonschema::validator_for(&tool["inputSchema"]).unwrap();
    assert!(validator.is_valid(&json!({"resource_id":"host/@7", "text":"hi"})));
    assert!(validator.is_valid(&json!({"target":"work", "text":"hi"})));
    assert!(!validator.is_valid(&json!({"text":"hi"})));
    assert!(!validator.is_valid(&json!({"resource_id":"@7", "text":"hi", "background":true})));
    assert!(!validator.is_valid(&json!({"resource_id":"@7", "target":"work", "text":"hi"})));
    for invalid in [
        json!({"resource_id":"work"}),
        json!({"resource_id":"#tag"}),
        json!({"resource_id":7}),
        json!({"resource_id":"@7","target":"@8"}),
    ] {
        assert!(crate::contracts::normalize_target(invalid).is_err());
    }
}
#[test]
fn structured_content_and_text_are_the_same_document_for_success_and_errors() {
    let error = crate::tools::contract_error("no_server", "missing", "start a test server", 1);
    for (document, is_error) in [(json!({"sessions":[]}), false), (error.document(), true)] {
        let content = crate::tool_content(&document, is_error);
        assert_eq!(content["structuredContent"], document);
        assert_eq!(content["isError"], is_error);
        let text: Value =
            serde_json::from_str(content["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(text, document);
    }
}
#[tokio::test]
async fn successful_resource_inspection_allows_refused_metadata_reads() {
    use phux_client::testkit::{ScriptSpec, ScriptedServer};
    use phux_protocol::ids::{ResourceId, ResourceKind, SessionId, WindowId};
    use phux_protocol::wire::frame::ErrorCode;
    use phux_protocol::wire::info::{ResourceInfo, SessionSnapshot};
    let temp = tempfile::tempdir().unwrap();
    let socket = temp.path().join("inspect.sock");
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    let state = SessionSnapshot::new(SessionId::new(1), WindowId::new(1), ResourceId::local(7))
        .with_resources(vec![
            ResourceInfo::new(ResourceId::local(7), WindowId::new(1), 0, 0)
                .with_kind(ResourceKind::AgentSession),
        ]);
    let spec = ScriptSpec::new()
        .state(state)
        .refuse_metadata(ErrorCode::PermissionDenied, "permission denied");
    let server = tokio::spawn(async move { ScriptedServer::accept(&listener, spec).await });
    let document = crate::tools::call_registered(
        "phux_resource_show",
        &json!({"target":"@7","socket":socket}),
    )
    .await
    .unwrap();
    server.await.unwrap();
    assert!(document["tags"].is_null());
    validate_output("phux_resource_show", &document);
}

#[test]
fn project_contract_advertises_the_actual_repository_field() {
    let doc = json!({"schema_version":1,"repo":{"path":"/checkout","head":null,"branch":null,"detached":true},"worktrees":[]});
    validate_output("phux_project_inspect", &doc);
}

#[test]
fn resource_receipts_expose_canonical_local_and_satellite_ids() {
    for (doc, expected) in [
        (json!({"terminal_id":7}), "@7"),
        (
            json!({"terminal_id":7,"satellite":"region/@build"}),
            "region/@build/@7",
        ),
        (json!({"resource":"host/@7"}), "host/@7"),
    ] {
        assert_eq!(
            crate::contracts::result_document(doc)["resource_id"],
            expected
        );
    }
}

#[test]
fn initialization_negotiates_supported_older_hosts() {
    for version in ["2024-11-05", "2025-03-26", crate::MCP_PROTOCOL_VERSION] {
        assert_eq!(
            crate::initialize_result(Some(&json!({"protocolVersion":version})))["protocolVersion"],
            version
        );
    }
    assert_eq!(
        crate::initialize_result(Some(&json!({"protocolVersion":"future"})))["protocolVersion"],
        crate::MCP_PROTOCOL_VERSION
    );
}

#[tokio::test]
async fn exact_resource_id_does_not_require_an_inventory_connection() {
    let selector = crate::tools::parse_selector("host/@7").unwrap();
    let id = crate::tools::resolve_kinded(
        std::path::Path::new("/nonexistent/no-inventory.sock"),
        &selector,
        true,
    )
    .await
    .unwrap()
    .id;
    assert_eq!(phux_client::selector::format_terminal_id(&id), "host/@7");
}
/// No published schema carries an integer-width `format` word (Ajv-based
/// clients print a warning per word), while a property named `format` stays.
#[test]
fn tool_schemas_carry_no_integer_width_formats() {
    let catalog = crate::tools::catalog();
    let text = catalog.to_string();
    for word in [
        "\"uint32\"",
        "\"uint64\"",
        "\"int64\"",
        "\"uint\"",
        "\"double\"",
    ] {
        assert!(
            !text.contains(&format!("\"format\":{word}")),
            "{word} survives"
        );
    }
    assert!(
        text.contains("\"format\":{"),
        "a property named format is kept"
    );
}

fn disabled_share() -> phux_client::testkit::ScriptSpec {
    use phux_protocol::caps::{ServerFeatureExt2, ServerFeatureExt2Set};
    phux_client::testkit::ScriptSpec::new()
        .server_features_ext2(ServerFeatureExt2Set::all().without(ServerFeatureExt2::Share))
}

#[derive(Clone, Default)]
struct Seen(std::sync::Arc<std::sync::Mutex<Vec<&'static str>>>);

fn file_share(
    body: &'static [u8],
    rev: u64,
    seen: Seen,
) -> impl Fn() -> phux_client::testkit::ScriptSpec + Send + 'static {
    move || {
        use phux_protocol::share::{ShareAnswer, ShareEntry, ShareRequest};
        let seen = seen.clone();
        let body = body.to_vec();
        phux_client::testkit::ScriptSpec::new().share_responder(move |_name, request| {
            seen.0.lock().expect("seen").push(match request {
                ShareRequest::Read { .. } => "read",
                ShareRequest::Write { .. } => "write",
                ShareRequest::Edit { .. } => "edit",
                ShareRequest::Ls { .. } => "ls",
                ShareRequest::Rm { .. } => "rm",
                ShareRequest::Mv { .. } => "mv",
                ShareRequest::Grep { .. } => "grep",
                ShareRequest::Restore { .. } => "restore",
                ShareRequest::Changes { .. } => "changes",
            });
            let answer = match request {
                ShareRequest::Read { offset, max, .. } => {
                    let start = usize::try_from(*offset).unwrap_or(body.len());
                    let end = start.saturating_add(*max as usize).min(body.len());
                    let data = if start >= body.len() {
                        Vec::new()
                    } else {
                        body[start..end].to_vec()
                    };
                    ShareAnswer::Read {
                        rev,
                        sha256: "abc".to_owned(),
                        size: body.len() as u64,
                        offset: *offset,
                        data,
                    }
                }
                ShareRequest::Ls { prefix } => ShareAnswer::Ls {
                    prefix: prefix.clone(),
                    baselined: true,
                    entries: vec![ShareEntry {
                        name: "note".to_owned(),
                        directory: false,
                        size: body.len() as u64,
                        rev,
                    }],
                },
                ShareRequest::Write { end, data, .. } => ShareAnswer::Write {
                    rev: if *end { rev.saturating_add(1) } else { 0 },
                    sha256: if *end {
                        "abc".to_owned()
                    } else {
                        String::new()
                    },
                    size: data.len() as u64,
                    seq: 1,
                    staged: !*end,
                },
                ShareRequest::Rm { path, .. } => ShareAnswer::Removed {
                    path: path.clone(),
                    seq: 2,
                },
                ShareRequest::Changes { after, .. } => ShareAnswer::Changes {
                    changes: Vec::new(),
                    cursor: *after,
                },
                ShareRequest::Edit { .. }
                | ShareRequest::Mv { .. }
                | ShareRequest::Grep { .. }
                | ShareRequest::Restore { .. } => ShareAnswer::Error {
                    code: phux_protocol::share::ShareCode::NotFound,
                    detail: None,
                    current_rev: None,
                    current_sha: None,
                },
            };
            serde_json::to_string(&answer).expect("share answer")
        })
    }
}

async fn call_share(
    tool: &str,
    mut args: Value,
    spec: impl Fn() -> phux_client::testkit::ScriptSpec + Send + 'static,
) -> Result<Value, crate::tools::ToolError> {
    let dir = tempfile::tempdir().expect("temp dir");
    let (socket, server) = phux_client::testkit::spawn_serve_every(dir.path(), spec);
    args["socket"] = json!(socket);
    let result = crate::tools::dispatch(tool, &args).await;
    server.abort();
    result
}

/// A share call that cannot publish yet fails with a typed error. Calls with a
/// base revision read the file first and never write.
#[tokio::test]
async fn unpublishable_share_calls_fail_without_writing() {
    let write = |base_rev: u64| json!({"name": "notes", "path": "note", "text": "next", "base_rev": base_rev});
    let edit = |base_rev: u64| json!({"name": "notes", "path": "note", "base_rev": base_rev, "old": "ab", "new": "AB"});
    let stale = ("current_rev", json!(4));
    let s05 = ("waiting_on", json!("S05"));
    let cases = [
        (
            "phux_share_write",
            write(1),
            "stale_revision",
            stale.clone(),
            None,
        ),
        (
            "phux_share_edit",
            edit(1),
            "stale_revision",
            stale,
            Some("current_rev"),
        ),
        (
            "phux_share_edit",
            edit(4),
            "not_yet_available",
            s05.clone(),
            Some("not yet available"),
        ),
        (
            "phux_share_write",
            write(4),
            "not_yet_available",
            s05,
            Some("not yet available"),
        ),
        (
            "phux_share_changes",
            json!({"name": "notes", "since_seq": 0}),
            "not_yet_available",
            ("waiting_on", json!("S06")),
            None,
        ),
    ];
    for (tool, args, code, (key, value), message) in cases {
        let seen = Seen::default();
        let error = call_share(tool, args.clone(), file_share(b"abcdef", 4, seen.clone()))
            .await
            .expect_err(tool);
        let document = error.document();
        assert_eq!(document["error"]["code"], code, "{tool} {args}");
        assert_eq!(document["error"][key], value, "{tool} {args}");
        if let Some(fragment) = message {
            let text = document["error"]["message"].as_str().expect("message");
            assert!(text.contains(fragment), "{tool} {args}: {text}");
        }
        if args.get("base_rev").is_some() {
            assert_eq!(*seen.0.lock().expect("seen"), ["read"], "{tool} {args}");
        }
    }
}

#[tokio::test]
async fn share_grep_forwards_scope_and_reports_partial_results()
-> Result<(), crate::tools::ToolError> {
    for prefix in ["", "docs"] {
        let mut args = json!({"name": "notes", "pattern": "^todo"});
        if !prefix.is_empty() {
            args["path"] = json!(prefix);
        }
        let result = call_share("phux_share_grep", args, move || {
            use phux_protocol::share::ShareRequest;
            phux_client::testkit::ScriptSpec::new().share_responder(move |name, request| {
                assert_eq!(name, "notes");
                assert_eq!(
                    request,
                    &ShareRequest::Grep {
                        prefix: prefix.to_owned(),
                        pattern: "^todo".to_owned(),
                        fixed: false,
                        context: 0,
                        max_matches: 0,
                        all: false,
                    }
                );
                json!({"op": "grep", "matches": [{"path": "docs/a", "line": 3, "text": "todo"}],
                    "truncated": prefix.is_empty()})
                .to_string()
            })
        })
        .await?;
        assert_eq!(
            result,
            json!({
                "schema_version": 1, "name": "notes", "truncated": prefix.is_empty(),
                "matches": [{"path": "docs/a", "line": 3, "text": "todo"}]
            })
        );
    }
    Ok(())
}

#[tokio::test]
async fn share_ls_reports_whether_the_listing_is_baselined() {
    for baselined in [false, true] {
        let document = call_share("phux_share_ls", json!({"name": "notes"}), move || {
            use phux_protocol::share::{ShareAnswer, ShareRequest};
            phux_client::testkit::ScriptSpec::new().share_responder(move |_name, request| {
                let ShareRequest::Ls { prefix } = request else {
                    panic!("expected ls");
                };
                serde_json::to_string(&ShareAnswer::Ls {
                    prefix: prefix.clone(),
                    entries: Vec::new(),
                    baselined,
                })
                .expect("share answer")
            })
        })
        .await
        .expect("ls");
        assert_eq!(document["baselined"], json!(baselined), "{document}");
    }
}

#[tokio::test]
async fn a_share_error_keeps_current_rev_and_current_sha() {
    let error = call_share(
        "phux_share_read",
        json!({"name": "notes", "path": "note"}),
        || {
            use phux_protocol::share::{ShareAnswer, ShareCode};
            phux_client::testkit::ScriptSpec::new().share_responder(|_name, _request| {
                serde_json::to_string(&ShareAnswer::Error {
                    code: ShareCode::StaleRevision,
                    detail: Some("file changed after read".to_owned()),
                    current_rev: Some(4),
                    current_sha: Some("abc".to_owned()),
                })
                .expect("share answer")
            })
        },
    )
    .await
    .expect_err("the server refused the read");
    let document = error.document();
    assert_eq!(document["error"]["code"], "stale_revision");
    assert_eq!(document["error"]["detail"], "file changed after read");
    assert_eq!(document["error"]["current_rev"], 4);
    assert_eq!(document["error"]["current_sha"], "abc");
}

#[tokio::test]
async fn share_read_pages_by_lines_and_bytes() {
    let lines = call_share(
        "phux_share_read",
        json!({"name": "notes", "path": "note", "line": 2, "max_lines": 1}),
        file_share(b"alpha\nbeta\ngamma\n", 3, Seen::default()),
    )
    .await
    .expect("line page");
    validate_output("phux_share_read", &lines);
    assert_eq!(lines["lines"], json!(["beta"]));
    assert_eq!(lines["line"], 2);
    assert_eq!(lines["truncated"], true);
    assert_eq!(lines["next_line"], 3);
    assert_eq!(lines["rev"], 3);

    let bytes = call_share(
        "phux_share_read",
        json!({"name": "notes", "path": "note", "offset": 2, "max_bytes": 2}),
        file_share(b"abcdef", 3, Seen::default()),
    )
    .await
    .expect("byte page");
    validate_output("phux_share_read", &bytes);
    assert_eq!(bytes["text"], "cd");
    assert_eq!(bytes["offset"], 2);
    assert_eq!(bytes["truncated"], true);
    assert_eq!(bytes["next_offset"], 4);
}

#[tokio::test]
async fn share_tools_report_share_disabled_when_the_flag_is_off() {
    let calls = [
        ("phux_share_ls", json!({"name": "notes"})),
        ("phux_share_read", json!({"name": "notes", "path": "note"})),
        (
            "phux_share_write",
            json!({"name": "notes", "path": "note", "text": "x", "if_absent": true}),
        ),
        (
            "phux_share_edit",
            json!({"name": "notes", "path": "note", "base_rev": 1, "old": "a", "new": "b"}),
        ),
        ("phux_share_grep", json!({"name": "notes", "pattern": "a"})),
        ("phux_share_changes", json!({"name": "notes"})),
        ("phux_share_rm", json!({"name": "notes", "path": "note"})),
    ];
    for (tool, args) in calls {
        let error = call_share(tool, args, disabled_share)
            .await
            .expect_err(tool);
        assert_eq!(
            error.document()["error"]["code"],
            "share_disabled",
            "{tool}"
        );
        assert_eq!(
            error.document()["error"]["message"],
            "share disabled",
            "{tool}"
        );
    }
}

#[tokio::test]
async fn if_absent_write_uses_the_share_client() {
    let seen = Seen::default();
    let wrote = call_share(
        "phux_share_write",
        json!({"name": "notes", "path": "note", "text": "hi", "if_absent": true}),
        file_share(b"", 1, seen.clone()),
    )
    .await
    .expect("write");
    validate_output("phux_share_write", &wrote);
    assert_eq!(wrote["rev"], 2);
    assert_eq!(wrote["staged"], false);
    assert_eq!(*seen.0.lock().expect("seen"), ["write"]);
}

#[tokio::test]
async fn share_rm_removes_the_named_file() {
    let seen = Seen::default();
    let removed = call_share(
        "phux_share_rm",
        json!({"name": "notes", "path": "note"}),
        file_share(b"abcdef", 4, seen.clone()),
    )
    .await
    .expect("rm");
    validate_output("phux_share_rm", &removed);
    assert_eq!(removed["path"], "note");
    assert_eq!(removed["seq"], 2);
    assert_eq!(*seen.0.lock().expect("seen"), ["rm"]);
}
