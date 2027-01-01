//! MCP tool annotations (`readOnlyHint`, `destructiveHint`) and the shared
//! `confirm` check, both from the tool's [`crate::tool_table`] row.
//!
//! A tool that [ends something](Touches::Ends) needs `confirm: true`, unless
//! this call is one that can be taken back (`freeze`, `resume`) or releases
//! nothing (`deny`). A tool with no row is annotated as a destructive write.

use serde_json::{Value, json};

use crate::tool_table::{self, Surface, Touches, UNMAPPED};
use crate::tools::ToolError;

/// The one `confirm` check: a call that ends something needs `confirm: true`.
///
/// # Errors
///
/// A [`ToolError`] naming the tool when `confirm` is absent or not `true`.
pub(crate) fn require_confirmation(tool: &str, args: &Value) -> Result<(), ToolError> {
    let ends = tool_table::row(tool).filter(|row| row.touches == Touches::Ends);
    let Some(Surface::Cli(verb)) = ends.map(|row| row.surface) else {
        return Ok(());
    };
    if is_harmless(tool, args) || args.get("confirm") == Some(&Value::Bool(true)) {
        return Ok(());
    }
    let message = format!("{tool} is destructive; pass `confirm: true`");
    let mut retry_args = args.clone();
    if let Some(object) = retry_args.as_object_mut() {
        object.insert("confirm".to_owned(), Value::Bool(true));
    }
    Err(ToolError::with_document(
        message.clone(),
        json!({
            "schema_version": 1,
            "error": { "code": "confirmation_required", "message": message },
            "approval": {
                "kind": "explicit_confirmation",
                "required": true,
                "effect": verb,
                "retry": { "tool": tool, "arguments": retry_args },
                "policy": "An authorized caller must approve this exact effect before retrying. This is not server authorization.",
            },
        }),
    ))
}

/// Whether this one call of a tool that ends something ends nothing.
fn is_harmless(tool: &str, args: &Value) -> bool {
    let arg = |name| args.get(name).and_then(Value::as_str);
    match tool {
        "phux_signal" => arg("signal")
            .and_then(phux_client::signal::signal_named)
            .is_some_and(|signal| !phux_client::signal::is_dangerous(signal)),
        "phux_approve" => arg("decision") == Some("deny"),
        _ => false,
    }
}

/// Add `annotations` to every tool descriptor in `tools`.
pub(crate) fn annotate(tools: &mut Value) {
    let Value::Array(entries) = tools else {
        return;
    };
    for entry in entries {
        let name = entry.get("name").and_then(Value::as_str);
        let hints = name.and_then(tool_table::hints_for).unwrap_or(UNMAPPED);
        let annotations = json!({
            "readOnlyHint": hints.read_only,
            "destructiveHint": hints.destructive,
        });
        entry["annotations"] = annotations;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tool_table::TOOLS;

    /// One fact, three consumers: the row, MCP's `destructiveHint` and
    /// `confirm`, and the `--yes` of the verb.
    #[test]
    fn who_ends_something_confirms_here_and_on_the_command_line() {
        let inputs: Value = serde_json::from_str(include_str!("cli_inputs.json")).unwrap();
        for row in TOOLS {
            let tool = row.name;
            let confirms = row.touches == Touches::Ends;
            let has_yes = match row.surface {
                Surface::Cli(verb) => inputs[verb]["properties"].get("yes").is_some(),
                Surface::AutomationOnly(_) => false,
            };
            assert_eq!(confirms, has_yes, "{tool} and --yes");
            for args in [json!({}), json!({ "confirm": false })] {
                assert_eq!(
                    require_confirmation(tool, &args).is_err(),
                    confirms,
                    "{tool}"
                );
            }
            assert!(require_confirmation(tool, &json!({ "confirm": true })).is_ok());
            if confirms {
                assert!(tool_table::hints(row.touches).destructive, "{tool}");
            }
        }
        for (tool, args, is_fine) in [
            ("phux_signal", json!({ "signal": "freeze" }), true),
            ("phux_signal", json!({ "signal": "resume" }), true),
            ("phux_signal", json!({ "signal": "interrupt" }), false),
            ("phux_signal", json!({ "signal": "terminate" }), false),
            ("phux_signal", json!({ "signal": "kill" }), false),
            ("phux_signal", json!({ "signal": "no such" }), false),
            ("phux_approve", json!({ "decision": "deny" }), true),
            ("phux_approve", json!({ "decision": "approve" }), false),
        ] {
            assert_eq!(require_confirmation(tool, &args).is_ok(), is_fine, "{args}");
        }
    }

    #[test]
    fn an_unmapped_tool_is_a_destructive_write() {
        let mut tools = json!([{ "name": "phux_not_in_the_table" }]);
        annotate(&mut tools);
        assert_eq!(tools[0]["annotations"]["readOnlyHint"], false);
        assert_eq!(tools[0]["annotations"]["destructiveHint"], true);
    }
}
