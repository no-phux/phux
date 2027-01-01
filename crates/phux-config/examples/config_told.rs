//! What this crate says of made-up configs, for the port of it to Blood:
//! `config_told CASES` reads a file of cases and prints one JSON value for each.
//!
//! A case begins at a line `### NAME`, and a file of it at `## PATH`; its main
//! file is `config.toml`. `$DIR` in a file is the folder of the case, and so it
//! is in what is printed.

#![allow(
    clippy::print_stdout,
    clippy::unwrap_used,
    missing_docs,
    reason = "a program for tests"
)]

use std::path::Path;

use phux_config::settings::{CATALOG, Edit, SettingKind, apply_edit, parse_input};
use phux_config::{Config, check, merged_config_with_provenance, parse_with_defaults};
use serde_json::{Value, json};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args[0] == "--catalog" {
        for row in CATALOG {
            let (low, high, words) = match row.kind {
                SettingKind::Integer { min, max } | SettingKind::OptionalInteger { min, max } => {
                    (min, max, Vec::new())
                }
                SettingKind::Choice(words) => (0, 0, words.to_vec()),
                _ => (0, 0, Vec::new()),
            };
            let kind = format!("{:?}", row.kind);
            let kind = kind.split([' ', '(']).next().unwrap();
            println!(
                "{}",
                json!({
                    "key": row.key, "section": format!("{:?}", row.section), "kind": kind,
                    "low": low, "high": high, "words": words, "summary": row.summary,
                    "detail": row.detail, "applies": format!("{:?}", row.applies),
                })
            );
        }
        return;
    }
    let text = std::fs::read_to_string(&args[0]).unwrap();
    let start = serde_json::to_value(Config::default()).unwrap();
    for case in text.split("### ").skip(1) {
        let (name, files) = case.split_once('\n').unwrap();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let root = root.to_str().unwrap();
        for file in format!("\n{files}").split("\n## ").skip(1) {
            let (path, text) = file.split_once('\n').unwrap();
            let path = Path::new(root).join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text.replace("$DIR", root)).unwrap();
        }
        let told = tell(&Path::new(root).join("config.toml"), &start);
        let told = json!({"name": name, "told": told});
        println!("{}", told.to_string().replace(root, "$DIR"));
    }
}

fn tell(path: &Path, start: &Value) -> Value {
    let text = std::fs::read_to_string(path).unwrap();
    let loaded = match parse_with_defaults(&text, path) {
        Ok(config) => {
            let mut changed = serde_json::Map::new();
            differ(start, &serde_json::to_value(config).unwrap(), "", &mut changed);
            json!({"ok": changed})
        }
        Err(error) => json!({"error": error.to_string()}),
    };
    let checked = match check::check(&text, path) {
        Ok(report) => Value::from_iter(report.findings.iter().map(|one| {
            json!([one.path, one.fault.label(), one.message, one.origin(), format!("{:?}", one.severity)])
        })),
        Err(error) => json!(error.to_string()),
    };
    let set_by = match merged_config_with_provenance(&text, path) {
        Ok((_, provenance)) => Value::from_iter(
            provenance
                .keys
                .iter()
                .filter(|(_, origin)| origin.layer > 0)
                .map(|(key, origin)| json!([key, origin.layer, origin.elements])),
        ),
        Err(_) => Value::Null,
    };
    let edits = text.lines().filter_map(|line| line.strip_prefix("#: "));
    let edits: Vec<Value> = edits.map(|line| edited(&text, path, line)).collect();
    json!({"loaded": loaded, "checked": checked, "set_by": set_by, "edits": edits})
}

/// `#: KEY = TEXT` in a config sets the key as `phux config set` does, and
/// `#: KEY` takes it out.
fn edited(text: &str, path: &Path, line: &str) -> Value {
    let (key, input) = line.split_once(" = ").unwrap_or((line, ""));
    let kind = CATALOG.iter().find(|row| row.key == key).map(|row| row.kind);
    let edit = match (input, kind) {
        ("", _) => Ok(Edit::Unset),
        (input, kind) => parse_input(kind.unwrap_or(SettingKind::Text), input),
    };
    let edit = match edit {
        Ok(edit) => edit,
        Err(why) => return json!([line, "error", why]),
    };
    match apply_edit(text, key, edit, path) {
        Ok(done) => json!([line, "text", done.text, done.line]),
        Err(error) => json!([line, "error", error.to_string()]),
    }
}

/// The leaves of `now` that `start` has not.
fn differ(start: &Value, now: &Value, at: &str, out: &mut serde_json::Map<String, Value>) {
    match (start, now) {
        (Value::Object(old), Value::Object(new)) if !new.is_empty() => {
            for (key, value) in new {
                let path = if at.is_empty() { key.clone() } else { format!("{at}/{key}") };
                differ(old.get(key).unwrap_or(&Value::Null), value, &path, out);
            }
        }
        _ if start != now => {
            out.insert(at.to_owned(), now.clone());
        }
        _ => {}
    }
}
