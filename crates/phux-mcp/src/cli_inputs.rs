//! Input schemas and argv for the CLI residue tools, read from the CLI's
//! grammar.
//!
//! `cli_inputs.json` is the `phux` usage spec rendered per residue verb
//! (`just docs-gen` writes it and a `phux` test pins it): every flag and
//! positional as a JSON Schema property under its CLI name, described by its
//! CLI help, where a flag the tool takes (`--allow-unlisted`) reads as its
//! argument (`allow_unlisted`), and the positionals in order. A tool lists
//! the MCP arguments it takes; each is the CLI argument of the same name,
//! `_` for `-`, unless [`RENAMES`] says otherwise, and is required when the
//! CLI requires it. `action` names the subcommand of a verb that is only a
//! group (`archive export`). Free strings and lists get the bounds the
//! residue handlers enforce ([`crate::cli_adapter::bounded_string`]). The
//! tool's overlay patches what only MCP has, such as an integer
//! `timeout_secs` where the CLI takes a duration; a `null` in it removes the
//! key, and `"required": true` requires the argument. [`strict`] checks a
//! call against the schema and [`argv`] builds the command line from it.

use std::collections::HashMap;
use std::sync::LazyLock;

use serde_json::{Map, Value, json};

use crate::tool_table::{Surface, row};
use crate::tools::{ToolError, strict_object};

/// MCP arguments named apart from their CLI argument: the tool (`""` for
/// any), the MCP name, then the CLI name. MCP names are a contract; keep
/// them when a flag is renamed.
const RENAMES: &[(&str, &str, &str)] = &[
    ("", "timeout_secs", "timeout"),
    // `phux new --json` takes the name as `--session`, not as NAME.
    ("phux_new", "name", "session"),
    // The handler passes whether `lifetime` is `ephemeral`.
    ("phux_new", "lifetime", "ephemeral"),
];

/// Tools that run their verb without `--json`: `archive export` prints the
/// archive itself and has no `--json`.
const PLAIN: &[&str] = &["phux_archive"];

static CLI: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("cli_inputs.json")).unwrap_or_default());

/// `tool`'s CLI verb (`agent wait`).
fn verb(tool: &str) -> &'static str {
    match row(tool).map(|row| row.surface) {
        Some(Surface::Cli(verb)) => verb,
        _ => "",
    }
}

/// The CLI name of `tool`'s argument `arg`.
fn cli_name(tool: &str, arg: &str) -> String {
    RENAMES
        .iter()
        .find(|(only, mcp, _)| (only.is_empty() || *only == tool) && *mcp == arg)
        .map_or_else(|| arg.replace('_', "-"), |(_, _, cli)| (*cli).to_owned())
}

/// The CLI argument `name` of `verb`, or of one of its subcommands.
fn cli_property(verb: &str, name: &str) -> Value {
    let cli = &CLI[verb];
    let subcommands = cli["subcommands"].as_array().into_iter().flatten();
    std::iter::once(cli)
        .chain(
            subcommands
                .filter_map(Value::as_str)
                .map(|sub| &CLI[format!("{verb} {sub}").as_str()]),
        )
        .map(|cli| &cli["properties"][name])
        .find(|property| property.is_object())
        .cloned()
        .unwrap_or_default()
}

/// `tool`'s `tools/list` entry: `args` from its CLI verb, patched by
/// `overlay` (`{ arg: { key: value } }`).
pub(crate) fn schema(tool: &str, description: &str, args: &[&str], overlay: &Value) -> Value {
    let verb = verb(tool);
    let cli = &CLI[verb];
    let mut properties = Map::new();
    let mut required = Vec::new();
    let names: Vec<(&str, String)> = args.iter().map(|&arg| (arg, cli_name(tool, arg))).collect();
    for (arg, name) in &names {
        let (arg, name) = (*arg, name.as_str());
        let mut property = match arg {
            // `--socket` is the root's global flag, so no verb lists it.
            "socket" => json!({ "type": "string" }),
            "action" => json!({ "type": "string", "enum": cli["subcommands"] }),
            _ => cli_property(verb, name),
        };
        debug_assert!(
            property.is_object() && (arg != "action" || cli["subcommands"].is_array()),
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
                if key == "required" {
                    required.push(arg);
                } else if value.is_null() {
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

/// The command line running `tool` with `args`, MCP names whose values
/// [`strict`] checked: the verb (and `action`, its subcommand), each flag
/// `args` sets in CLI order, `--json`, `--socket`, then `--` and the
/// positionals in CLI order, so a value starting with `-` is never read as a
/// flag. A boolean flag is passed when `true`, a list flag once per item,
/// and an object as its JSON text.
pub(crate) fn argv(tool: &str, args: &Value) -> Vec<String> {
    let verb = args["action"].as_str().map_or_else(
        || self::verb(tool).to_owned(),
        |action| format!("{} {action}", self::verb(tool)),
    );
    let cli = &CLI[verb.as_str()];
    let given: HashMap<String, &Value> = args
        .as_object()
        .into_iter()
        .flatten()
        .map(|(arg, value)| (cli_name(tool, arg), value))
        .collect();
    let positionals: Vec<&str> = cli["positionals"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let mut command: Vec<String> = verb.split(' ').map(str::to_owned).collect();
    for name in cli["properties"]
        .as_object()
        .into_iter()
        .flat_map(Map::keys)
    {
        let Some(value) = given
            .get(name)
            .filter(|_| !positionals.contains(&name.as_str()))
        else {
            continue;
        };
        match value {
            Value::Bool(set) => {
                if *set {
                    command.push(format!("--{name}"));
                }
            }
            _ => {
                for word in words(value) {
                    command.extend([format!("--{name}"), word]);
                }
            }
        }
    }
    if !PLAIN.contains(&tool) {
        command.push("--json".to_owned());
    }
    if let Some(socket) = args["socket"].as_str() {
        command.extend(["--socket".to_owned(), socket.to_owned()]);
    }
    let positionals: Vec<String> = positionals
        .iter()
        .filter_map(|name| given.get(*name))
        .flat_map(|value| words(value))
        .collect();
    if !positionals.is_empty() {
        command.push("--".to_owned());
        command.extend(positionals);
    }
    command
}

/// One argv word per string, number, or object; one per item of a list.
fn words(value: &Value) -> Vec<String> {
    match value {
        Value::String(text) => vec![text.clone()],
        Value::Number(number) => vec![
            number
                .as_f64()
                .map_or_else(|| number.to_string(), |n| n.to_string()),
        ],
        Value::Array(items) => items.iter().flat_map(words).collect(),
        other => vec![other.to_string()],
    }
}

/// The bounds `bounded_string` and `bounded_strings` enforce, on a free
/// string or a list.
pub(crate) fn bound(property: &mut Value) {
    match property["type"].as_str() {
        Some("string") if property.get("enum").is_none() => {
            if property.get("maxLength").is_none() {
                property["minLength"] = json!(1);
                property["maxLength"] = json!(4096);
            }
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

/// Refuse `args` with a key outside `schema`'s properties, without one it
/// requires, or with a value its property does not admit, so a handler
/// checks what [`schema`] declared.
pub(crate) fn strict(args: &Value, schema: &Value) -> Result<(), ToolError> {
    let properties = &schema["inputSchema"]["properties"];
    let allowed: Vec<&str> = properties
        .as_object()
        .into_iter()
        .flat_map(|properties| properties.keys().map(String::as_str))
        .collect();
    let required: Vec<&str> = schema["inputSchema"]["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    strict_object(args, &allowed, &required)?;
    for (arg, value) in args.as_object().into_iter().flatten() {
        let mut property = properties[arg].clone();
        if !admits(&property, value) {
            if let Some(object) = property.as_object_mut() {
                object.remove("description");
            }
            return Err(ToolError::new(rule(&property).map_or_else(
                || format!("`{arg}` must match {property}"),
                |rule| format!("`{arg}` must be {rule}"),
            )));
        }
    }
    Ok(())
}

/// `property`'s rule in words (`an integer from 0 to 86400`), or `None`
/// when it has a keyword not worded here (`pattern`, `const`), so the
/// caller shows the schema itself.
fn rule(property: &Value) -> Option<String> {
    const WORDED: &[&str] = &[
        "type",
        "enum",
        "minimum",
        "maximum",
        "exclusiveMinimum",
        "exclusiveMaximum",
        "minLength",
        "maxLength",
        "minItems",
        "maxItems",
        "items",
    ];
    let object = property.as_object()?;
    if object.keys().any(|key| !WORDED.contains(&key.as_str())) {
        return None;
    }
    if let Some(choices) = property["enum"].as_array() {
        let choices: Vec<String> = choices
            .iter()
            .map(|choice| {
                choice
                    .as_str()
                    .map_or_else(|| choice.to_string(), str::to_owned)
            })
            .collect();
        return Some(format!("one of: {}", choices.join(", ")));
    }
    // "1 to 4096", "at least 1", "at most 64", or nothing.
    let span = |min: &str, max: &str| match (property.get(min), property.get(max)) {
        (Some(min), Some(max)) => Some(format!("{min} to {max}")),
        (Some(min), None) => Some(format!("at least {min}")),
        (None, Some(max)) => Some(format!("at most {max}")),
        (None, None) => None,
    };
    let counted = |noun: &str, min: &str, max: &str, unit: &str| {
        span(min, max).map_or_else(
            || noun.to_owned(),
            |span| format!("{noun} of {span} {unit}"),
        )
    };
    Some(match property["type"].as_str()? {
        "boolean" => "a boolean".to_owned(),
        "object" => "an object".to_owned(),
        "string" => counted("a string", "minLength", "maxLength", "bytes"),
        "array" => {
            let list = counted("a list", "minItems", "maxItems", "items");
            match property.get("items") {
                Some(items) => format!("{list}, each {}", rule(items)?),
                None => list,
            }
        }
        noun @ ("integer" | "number") => {
            let mut words = vec![
                if noun == "integer" {
                    "an integer"
                } else {
                    "a number"
                }
                .to_owned(),
            ];
            let both = property.get("minimum").is_some() && property.get("maximum").is_some();
            words.extend(
                span("minimum", "maximum").map(
                    |span| {
                        if both { format!("from {span}") } else { span }
                    },
                ),
            );
            let exclusive = [
                ("exclusiveMinimum", "greater than"),
                ("exclusiveMaximum", "less than"),
            ]
            .into_iter()
            .filter_map(|(key, how)| property.get(key).map(|bound| format!("{how} {bound}")))
            .collect::<Vec<_>>()
            .join(" and ");
            if !exclusive.is_empty() {
                words.push(exclusive);
            }
            words.join(" ")
        }
        _ => return None,
    })
}

/// Whether `property` admits `value`: its type, `enum`, and the length,
/// count, and numeric bounds the tools declare. Lengths are bytes, as
/// [`crate::cli_adapter::bounded_string`] counts them.
fn admits(property: &Value, value: &Value) -> bool {
    let count = |n: usize, min: &str, max: &str| {
        let n = u64::try_from(n).unwrap_or(u64::MAX);
        property[min].as_u64().is_none_or(|bound| n >= bound)
            && property[max].as_u64().is_none_or(|bound| n <= bound)
    };
    let bounded = |key: &str, holds: fn(f64, f64) -> bool, n: f64| {
        property[key].as_f64().is_none_or(|bound| holds(n, bound))
    };
    let fits = match (property["type"].as_str(), value) {
        (Some("string"), Value::String(text)) => count(text.len(), "minLength", "maxLength"),
        (Some("array"), Value::Array(items)) => {
            count(items.len(), "minItems", "maxItems")
                && items.iter().all(|item| admits(&property["items"], item))
        }
        (Some("integer" | "number"), Value::Number(number)) => {
            let n = number.as_f64().unwrap_or(f64::NAN);
            (property["type"] == "number" || number.is_i64() || number.is_u64())
                && bounded("minimum", |n, bound| n >= bound, n)
                && bounded("maximum", |n, bound| n <= bound, n)
                && bounded("exclusiveMinimum", |n, bound| n > bound, n)
                && bounded("exclusiveMaximum", |n, bound| n < bound, n)
        }
        (Some("boolean"), Value::Bool(_)) | (Some("object"), Value::Object(_)) | (None, _) => true,
        _ => false,
    };
    fits && property["enum"]
        .as_array()
        .is_none_or(|choices| choices.contains(value))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{argv, strict};

    /// The shapes the converted tools rely on: a positional behind `--`
    /// even when it starts with `-`, a string `command` as one word, a
    /// renamed flag, a boolean flag only when set, a subcommand from
    /// `action`, and no `--json` for a plain tool.
    #[test]
    fn argv_is_built_from_the_cli_spec() {
        let cases = [
            (
                "phux_run",
                json!({ "target": "-x", "command": "cargo test", "timeout_secs": 600, "force": true, "socket": "/s" }),
                vec![
                    "run",
                    "--force",
                    "--timeout",
                    "600",
                    "--json",
                    "--socket",
                    "/s",
                    "--",
                    "-x",
                    "cargo test",
                ],
            ),
            (
                "phux_new",
                json!({ "name": "w", "lifetime": true, "command": ["htop", "-d"], "cwd": "/w", "idempotency_key": "k" }),
                vec![
                    "new",
                    "--cwd",
                    "/w",
                    "--ephemeral",
                    "--idempotency-key",
                    "k",
                    "--session",
                    "w",
                    "--json",
                    "--",
                    "htop",
                    "-d",
                ],
            ),
            (
                "phux_new",
                json!({ "name": "w", "lifetime": false }),
                vec!["new", "--session", "w", "--json"],
            ),
            (
                "phux_archive",
                json!({ "action": "export" }),
                vec!["archive", "export"],
            ),
            (
                "phux_perf_trace",
                json!({ "seconds": 5.0 }),
                vec!["perf", "trace", "--seconds", "5", "--json"],
            ),
            ("phux_status", json!({}), vec!["status", "--json"]),
        ];
        for (tool, args, expected) in cases {
            assert_eq!(argv(tool, &args), expected, "{tool} {args}");
        }
    }

    /// A value its property does not admit is refused before anything runs.
    #[test]
    fn strict_checks_values_against_the_schema() {
        let run = crate::tools::run_schema();
        assert!(strict(&json!({ "target": "@1", "command": "true" }), &run).is_ok());
        for args in [
            json!({ "target": "@1", "command": "" }),
            json!({ "target": "@1", "command": ["true"] }),
            json!({ "target": "@1", "command": "true", "timeout_secs": 0 }),
            json!({ "target": "@1", "command": "true", "timeout_secs": 1.5 }),
            json!({ "target": "@1", "command": "true", "force": "yes" }),
        ] {
            assert!(strict(&args, &run).is_err(), "{args}");
        }
        let new = crate::tools::new_schema();
        assert!(strict(&json!({ "name": "w", "lifetime": "forever" }), &new).is_err());
        assert!(strict(&json!({ "name": "w", "idempotency_key": "k" }), &new).is_err());
    }

    /// A refusal words the common rules, and shows any other as its schema.
    #[test]
    fn a_refusal_words_the_rule() {
        let property = |rule: Value| json!({ "inputSchema": { "properties": { "a": rule } } });
        for (rule, value, message) in [
            (
                json!({ "type": "integer", "minimum": 0, "maximum": 86400, "description": "d" }),
                json!(86401),
                "`a` must be an integer from 0 to 86400",
            ),
            (
                json!({ "type": "integer", "minimum": 1 }),
                json!(0),
                "`a` must be an integer at least 1",
            ),
            (
                json!({ "type": "number", "exclusiveMinimum": 0, "exclusiveMaximum": 1 }),
                json!(1.0),
                "`a` must be a number greater than 0 and less than 1",
            ),
            (
                json!({ "type": "string", "enum": ["ls", "add"] }),
                json!("rm"),
                "`a` must be one of: ls, add",
            ),
            (
                json!({ "type": "string", "minLength": 1, "maxLength": 4096 }),
                Value::Null,
                "`a` must be a string of 1 to 4096 bytes",
            ),
            (
                json!({ "type": "array", "maxItems": 64, "items": { "type": "string", "maxLength": 8 } }),
                json!(vec!["x"; 65]),
                "`a` must be a list of at most 64 items, each a string of at most 8 bytes",
            ),
            (
                json!({ "type": "boolean" }),
                json!(1),
                "`a` must be a boolean",
            ),
            (
                // Sorted keys, so the text holds with or without
                // `preserve_order`.
                json!({ "pattern": "^x$", "type": "string" }),
                json!(1),
                r#"`a` must match {"pattern":"^x$","type":"string"}"#,
            ),
        ] {
            let err = strict(&json!({ "a": value }), &property(rule)).unwrap_err();
            assert_eq!(err.0, message);
        }
    }
}
