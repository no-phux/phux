//! Input schemas for the CLI residue tools, read from the CLI's grammar.
//!
//! `cli_inputs.json` is the `phux` usage spec rendered per residue verb
//! (`just docs-gen` writes it and a `phux` test pins it): every flag and
//! positional as a JSON Schema property under its CLI name, described by its
//! CLI help, where a flag the tool takes (`--allow-unlisted`) reads as its
//! argument (`allow_unlisted`). A tool lists the MCP arguments it takes;
//! each is the CLI argument of the same name, `_` for `-`, unless
//! [`RENAMES`] says otherwise, and is required when the CLI requires it.
//! Free strings and lists get the bounds the residue handlers enforce
//! ([`crate::cli_adapter::bounded_string`]). The tool's overlay patches what
//! only MCP has, such as an integer `timeout_secs` where the CLI takes a
//! duration; a `null` in it removes the key.

use std::sync::LazyLock;

use serde_json::{Map, Value, json};

use crate::tool_table::{Surface, row};
use crate::tools::{ToolError, strict_object};

/// MCP arguments named apart from their CLI argument: MCP, then CLI. MCP
/// names are a contract; keep them when a flag is renamed.
const RENAMES: &[(&str, &str)] = &[("timeout_secs", "timeout")];

static CLI: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("cli_inputs.json")).unwrap_or_default());

/// `tool`'s `tools/list` entry: `args` from its CLI verb, patched by
/// `overlay` (`{ arg: { key: value } }`).
pub(crate) fn schema(tool: &str, description: &str, args: &[&str], overlay: &Value) -> Value {
    let verb = match row(tool).map(|row| row.surface) {
        Some(Surface::Cli(verb)) => verb,
        _ => "",
    };
    let cli = &CLI[verb];
    let mut properties = Map::new();
    let mut required = Vec::new();
    let names: Vec<(&str, String)> = args
        .iter()
        .map(|&arg| {
            let name = RENAMES
                .iter()
                .find(|(mcp, _)| *mcp == arg)
                .map_or_else(|| arg.replace('_', "-"), |(_, cli)| (*cli).to_owned());
            (arg, name)
        })
        .collect();
    for (arg, name) in &names {
        let (arg, name) = (*arg, name.as_str());
        // `--socket` is the root's global flag, so no verb lists it.
        let mut property = if arg == "socket" {
            json!({ "type": "string" })
        } else {
            cli["properties"][name].clone()
        };
        debug_assert!(
            property.is_object(),
            "`phux {verb}` has no `{name}` for {tool}'s `{arg}`; run `just docs-gen`"
        );
        if cli["required"]
            .as_array()
            .is_some_and(|listed| listed.iter().any(|required| *required == name))
        {
            required.push(arg);
        }
        if let Some(patch) = overlay.get(arg).and_then(Value::as_object) {
            for (key, value) in patch {
                if value.is_null() {
                    if let Some(object) = property.as_object_mut() {
                        object.remove(key);
                    }
                } else {
                    property[key] = value.clone();
                }
            }
        }
        if let Some(text) = property["description"].as_str() {
            let text = names.iter().fold(text.to_owned(), |text, (arg, name)| {
                text.replace(&format!("`--{name}`"), &format!("`{arg}`"))
            });
            property["description"] = json!(text);
        }
        bound(&mut property);
        properties.insert(arg.to_owned(), property);
    }
    crate::cli_tools::schema(tool, description, Value::Object(properties), &required)
}

/// The bounds `bounded_string` and `bounded_strings` enforce, on a free
/// string or a list.
fn bound(property: &mut Value) {
    match property["type"].as_str() {
        Some("string") if property.get("enum").is_none() => {
            property["minLength"] = json!(1);
            property["maxLength"] = json!(4096);
        }
        Some("array") => {
            if property.get("maxItems").is_none() {
                property["maxItems"] = json!(64);
            }
            bound(&mut property["items"]);
        }
        _ => {}
    }
}

/// Refuse `args` with a key outside `schema`'s properties or without one it
/// requires, so a handler checks the list [`schema`] declared.
pub(crate) fn strict(args: &Value, schema: &Value) -> Result<(), ToolError> {
    let input = &schema["inputSchema"];
    let allowed: Vec<&str> = input["properties"]
        .as_object()
        .into_iter()
        .flat_map(|properties| properties.keys().map(String::as_str))
        .collect();
    let required: Vec<&str> = input["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    strict_object(args, &allowed, &required)
}
