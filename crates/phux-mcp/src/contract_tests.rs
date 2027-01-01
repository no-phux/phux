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
fn every_tool_publishes_valid_schemas() {
    let is_valid = |tool: &Value, key: &str| {
        assert_eq!(tool[key]["type"], "object", "{} {key}", tool["name"]);
        jsonschema::validator_for(&tool[key])
            .unwrap_or_else(|error| panic!("{} {key}: {error}", tool["name"]));
    };
    let mut outputs = crate::contracts::output_schemas();
    for tool in crate::tools::catalog().as_array().unwrap() {
        is_valid(tool, "inputSchema");
        let name = tool["name"].as_str().unwrap();
        let row = crate::tool_table::row(name).unwrap();
        if outputs.remove(name).is_some() {
            is_valid(tool, "outputSchema");
        } else {
            assert!(
                row.touches.asks_server(),
                "{name} does not say what it gives"
            );
        }
    }
    assert!(outputs.is_empty(), "{outputs:?} is of no tool");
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
