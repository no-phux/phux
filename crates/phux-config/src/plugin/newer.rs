//! Read a manifest that also carries parts for a newer phux.
//!
//! `manifest = 2` says a package was written with a newer form in mind. This
//! phux then loads what it knows, leaves out the rest and lists it, so one
//! package can serve both. Without that line an unknown key is a typo and
//! still refuses the manifest.

use serde_json::Value as Schema;
use toml::{Table, Value};

use super::loader::RawPluginManifest;

/// The manifest form this phux reads in full.
const CURRENT_FORM: i64 = 1;

/// Read `input`, with every part of a newer form left out and named.
pub(super) fn read(input: &str) -> Result<(RawPluginManifest, Vec<String>), toml::de::Error> {
    let newer = toml::from_str::<Table>(input)
        .ok()
        .filter(|table| form(table).is_some_and(|form| form > CURRENT_FORM));
    // The text, not the table, so an error keeps its place in the file.
    let Some(mut table) = newer else {
        return Ok((toml::from_str(input)?, Vec::new()));
    };
    let mut skipped = Vec::new();
    let schema = super::manifest_schema();
    prune(&mut table, &schema, &schema, "", &mut skipped);
    drop_unreadable(&mut table, &mut skipped);
    Ok((Value::Table(table).try_into()?, skipped))
}

fn form(table: &Table) -> Option<i64> {
    table.get("manifest")?.as_integer()
}

/// Remove every key a strict reader would refuse, at any depth, and note where
/// it was. `node` is the part of `schema` that describes `table`.
fn prune(table: &mut Table, node: &Schema, schema: &Schema, at: &str, skipped: &mut Vec<String>) {
    let node = resolve(node, schema);
    let known = &node["properties"];
    if node["additionalProperties"] == false {
        table.retain(|key, _| {
            // The editor schema lists `x-append`, which only `config.toml`
            // has, and not `workspaces`, the old spelling of `profiles`.
            let old_name = at.is_empty() && key == "workspaces";
            let keep = old_name || (known.get(key).is_some() && !key.ends_with("-append"));
            if !keep {
                skipped.push(format!("{at}{key}"));
            }
            keep
        });
    }
    for (key, value) in table.iter_mut() {
        let Some(node) = known.get(key) else {
            continue;
        };
        match value {
            Value::Table(inner) => prune(inner, node, schema, &format!("{at}{key}."), skipped),
            Value::Array(entries) => {
                let node = &resolve(node, schema)["items"];
                for (n, entry) in entries.iter_mut().enumerate() {
                    if let Value::Table(inner) = entry {
                        let at = format!("{at}{}.", named(key, n, inner));
                        prune(inner, node, schema, &at, skipped);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Follow references and look through an optional's `null`.
fn resolve<'a>(node: &'a Schema, schema: &'a Schema) -> &'a Schema {
    if let Some(name) = node["$ref"].as_str() {
        let target = name.strip_prefix('#').and_then(|name| schema.pointer(name));
        return target.map_or(node, |target| resolve(target, schema));
    }
    for union in ["anyOf", "allOf"] {
        let branches = node[union].as_array().into_iter().flatten();
        if let Some(branch) = branches.into_iter().find(|branch| branch["type"] != "null") {
            return resolve(branch, schema);
        }
    }
    node
}

/// Leave out each entry that holds a value this phux can't read, such as a
/// place for a pane it has never heard of. The other entries stay.
fn drop_unreadable(table: &mut Table, skipped: &mut Vec<String>) {
    let head: Table = ["id", "name", "version", "min_phux_version"]
        .into_iter()
        .filter_map(|key| Some((key.to_owned(), table.get(key)?.clone())))
        .collect();
    let refusal = |key: &str, value: Value| {
        let mut alone = head.clone();
        alone.insert(key.to_owned(), value);
        let read = Value::Table(alone).try_into::<RawPluginManifest>();
        read.err().map(|error| error.message().trim().to_owned())
    };
    table.retain(|key, value| {
        if head.contains_key(key) {
            return true;
        }
        let Value::Array(entries) = value else {
            let refused = refusal(key, value.clone());
            skipped.extend(refused.iter().map(|why| format!("{key} ({why})")));
            return refused.is_none();
        };
        let mut n = 0;
        entries.retain(|entry| {
            let refused = refusal(key, Value::Array(vec![entry.clone()]));
            let name = entry.as_table().map(|entry| named(key, n, entry));
            n += 1;
            let name = name.unwrap_or_else(|| key.to_owned());
            skipped.extend(refused.iter().map(|why| format!("{name} ({why})")));
            refused.is_none()
        });
        true
    });
}

/// `panes[board]`, or by number when the entry has no name.
fn named(key: &str, n: usize, entry: &Table) -> String {
    let name = ["id", "name"]
        .iter()
        .find_map(|key| entry.get(*key)?.as_str());
    name.map_or_else(|| format!("{key}[{n}]"), |name| format!("{key}[{name}]"))
}
