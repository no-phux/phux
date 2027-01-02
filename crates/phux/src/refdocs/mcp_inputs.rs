//! The CLI half of the MCP tools that run a verb, rendered from the usage spec
//! into `crates/phux-mcp/src/cli_inputs.json`.
//!
//! The adapter does not link this crate, so it reads the generated file:
//! each residue verb's flags and positionals as JSON Schema properties,
//! keyed by their CLI names, and the positionals' order. A verb that is
//! only a group (`archive`) lists its subcommands, each rendered as a verb.
//! The adapter renames them, bounds them, adds what only MCP has, and
//! builds the argv from them (`crates/phux-mcp/src/cli_inputs.rs`). A tool
//! that runs its verb only on a 2.0 server has a schema of its own, so of that
//! verb only the names of the arguments are here. A test byte-compares the
//! file with this rendering; remedy: `gen-reference-docs`
//! of phux in Rust, and then `just docs-gen`, as the pages are not its own.

use serde_json::{Map, Value, json};
use usage::DoubleDash;
use usage::spec::CommandMeta;

use crate::Cli;
use phux_mcp::tool_table::{Exec, Surface, TOOLS};

/// Where `gen-reference-docs` writes the file, relative to the checkout root.
pub(crate) const FILE: &str = "crates/phux-mcp/src/cli_inputs.json";

/// Render the file: one entry per verb that a tool may run, keys sorted at
/// every level so the bytes do not depend on `serde_json`'s `preserve_order`.
pub(crate) fn render() -> String {
    let mut verbs = Map::new();
    for row in TOOLS {
        let has_schema = matches!(row.exec, Exec::Cli(_));
        let inputs_of = |meta| {
            if has_schema {
                verb_inputs(meta)
            } else {
                names_only(verb_inputs(meta))
            }
        };
        if let Surface::Cli(verb) = row.surface
            && (has_schema || row.touches.asks_server())
            && let Some(meta) = command(verb)
        {
            let mut inputs = inputs_of(meta);
            if meta.flags.iter().all(|flag| flag.hide || flag.builtin) && meta.args.is_empty() {
                let subcommands: Vec<_> = meta.subcommands.iter().filter(|sub| !sub.hide).collect();
                for sub in &subcommands {
                    verbs.insert(format!("{verb} {}", sub.cmd.name), inputs_of(sub));
                }
                inputs["subcommands"] = json!(
                    subcommands
                        .iter()
                        .map(|sub| sub.cmd.name)
                        .collect::<Vec<_>>()
                );
            }
            verbs.insert(verb.to_owned(), inputs);
        }
    }
    let mut out = serde_json::to_string_pretty(&sorted(Value::Object(verbs)))
        .unwrap_or_else(|err| format!("{{\"error\": \"{err}\"}}"));
    out.push('\n');
    out
}

/// The inputs of a verb whose tool has a schema of its own: what its arguments
/// are called, for the argv.
fn names_only(mut inputs: Value) -> Value {
    for (_, property) in inputs["properties"].as_object_mut().into_iter().flatten() {
        *property = json!({});
    }
    if let Some(inputs) = inputs.as_object_mut() {
        inputs.remove("required");
    }
    inputs
}

/// The command `verb` (`agent wait`) names in the usage spec. The parity
/// tests hold every mirrored verb to the spec, so a miss is caught there.
fn command(verb: &str) -> Option<&'static CommandMeta<'static>> {
    verb.split(' ').try_fold(Cli::spec().root, |meta, word| {
        meta.subcommands
            .iter()
            .copied()
            .find(|sub| sub.cmd.name == word)
    })
}

/// `meta`'s visible flags (but `--json`, which the adapter passes itself)
/// and positionals, which of them the CLI requires, the positionals in order,
/// and the one that the CLI takes only after `--`.
fn verb_inputs(meta: &CommandMeta<'_>) -> Value {
    let mut properties = Map::new();
    let mut required = Vec::new();
    let mut positionals = Vec::new();
    for flag in meta.flags.iter().filter(|flag| !flag.hide && !flag.builtin) {
        let Some(name) = flag.flag.longs.first().copied() else {
            continue;
        };
        if name == "json" {
            continue;
        }
        let schema = if flag.flag.takes_value {
            value_schema(
                flag.flag.variadic || flag.repeatable,
                &canonical(flag.choices, flag.extra.choice_aliases),
                flag.help,
            )
        } else {
            described(json!({ "type": "boolean" }), flag.help)
        };
        properties.insert(name.to_owned(), schema);
        if flag.required {
            required.push(name.to_owned());
        }
    }
    for arg in meta.args.iter().filter(|arg| !arg.hide) {
        let name = arg.arg.name.to_lowercase().replace('_', "-");
        let schema = value_schema(
            arg.arg.var,
            &canonical(arg.choices, arg.choice_aliases),
            arg.help,
        );
        if arg.required {
            required.push(name.clone());
        }
        positionals.push(name.clone());
        properties.insert(name, schema);
    }
    let mut inputs =
        json!({ "properties": properties, "required": required, "positionals": positionals });
    let mut args = meta.args.iter().filter(|arg| !arg.hide);
    if let Some(arg) = args.find(|arg| arg.arg.double_dash == DoubleDash::Required) {
        inputs["after_dashes"] = json!(arg.arg.name.to_lowercase().replace('_', "-"));
    }
    inputs
}

/// `choices` without the aliases the parser also accepts (`h` for
/// `horizontal`).
fn canonical<'a>(choices: &[&'a str], aliases: &[(&str, &str)]) -> Vec<&'a str> {
    choices
        .iter()
        .copied()
        .filter(|choice| !aliases.iter().any(|(_, alias)| alias == choice))
        .collect()
}

/// A string, or an array of them, limited to `choices` when it has any.
fn value_schema(many: bool, choices: &[&str], help: Option<&str>) -> Value {
    let mut item = json!({ "type": "string" });
    if !choices.is_empty() {
        item["enum"] = json!(choices);
    }
    let schema = if many {
        json!({ "type": "array", "items": item })
    } else {
        item
    };
    described(schema, help)
}

fn described(mut schema: Value, help: Option<&str>) -> Value {
    if let Some(help) = help {
        schema["description"] = json!(help);
    }
    schema
}

fn sorted(value: Value) -> Value {
    match value {
        Value::Object(object) => {
            let mut entries: Vec<_> = object.into_iter().collect();
            entries.sort_by(|(a, _), (b, _)| a.cmp(b));
            Value::Object(entries.into_iter().map(|(k, v)| (k, sorted(v))).collect())
        }
        Value::Array(items) => Value::Array(items.into_iter().map(sorted).collect()),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    /// The checked-in file is this rendering. Remedy: see above.
    #[test]
    fn checked_in_cli_inputs_match_the_usage_spec() {
        let root = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
        let on_disk =
            std::fs::read_to_string(root.join("../..").join(super::FILE)).unwrap_or_default();
        assert!(
            on_disk == super::render(),
            "{} is stale; run `cargo run -p phux -- gen-reference-docs`, then `just docs-gen`, and commit it",
            super::FILE
        );
    }
}
