//! The tool catalog says tab and pane: every agent reads these
//! descriptions, so they hold the same vocabulary as `phux --help`.

use serde_json::Value;

/// Every `description` string under `value`, labelled by its JSON path.
fn descriptions(value: &Value, path: &str, out: &mut Vec<(String, String)>) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                let here = format!("{path}.{key}");
                match (key.as_str(), child) {
                    ("description", Value::String(text)) => out.push((here, text.clone())),
                    _ => descriptions(child, &here, out),
                }
            }
        }
        Value::Array(items) => {
            for (index, child) in items.iter().enumerate() {
                descriptions(child, &format!("{path}[{index}]"), out);
            }
        }
        _ => {}
    }
}

/// The tool's own description and its input parameters' descriptions:
/// the text an agent reads to choose and call a tool.
#[test]
fn tool_text_uses_the_tab_and_pane_vocabulary() {
    let Value::Array(tools) = crate::tools::catalog() else {
        panic!("the catalog is a list");
    };
    let mut problems = Vec::new();
    for tool in &tools {
        let name = tool["name"].as_str().unwrap_or("?");
        let mut texts = Vec::new();
        if let Some(text) = tool["description"].as_str() {
            texts.push((String::new(), text.to_owned()));
        }
        descriptions(&tool["inputSchema"], ".inputSchema", &mut texts);
        for (path, text) in texts {
            for old in phux_design::vocabulary::old_names(&text) {
                problems.push(format!("{name}{path}: {old}"));
            }
        }
    }
    assert!(
        problems.is_empty(),
        "MCP tool text uses an old name for a tab or a pane:\n{}",
        problems.join("\n")
    );
}
