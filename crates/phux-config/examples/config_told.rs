//! What this crate says of made-up configs, for the port of it to Blood:
//! `config_told CASES` reads a file of cases and prints one JSON value for each.
//!
//! `config_told --catalog defaults` prints the settings of `[defaults]`, and
//! `config_told --catalog rest` all others.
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

use phux_config::settings::{CATALOG, Edit, SettingKind, SettingSection, apply_edit, parse_input};
use phux_config::{check, merged_config_with_provenance, parse_with_defaults};
use serde_json::{Value, json};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args[0] == "--catalog" {
        return tell_catalog(args[1] == "defaults");
    }
    let text = std::fs::read_to_string(&args[0]).unwrap();
    let start = parse_with_defaults("", Path::new("config.toml")).unwrap();
    let start = serde_json::to_value(start).unwrap();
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
        let told = json!([name, told]);
        println!("{}", told.to_string().replace(root, "$DIR"));
    }
}

/// One line for each setting: those of `[defaults]`, or all others.
fn tell_catalog(is_defaults: bool) {
    for row in CATALOG {
        if (row.section == SettingSection::Defaults) != is_defaults {
            continue;
        }
        let (low, high, words) = match row.kind {
            SettingKind::Integer { min, max } | SettingKind::OptionalInteger { min, max } => {
                (min, max, String::new())
            }
            SettingKind::Choice(words) => (0, 0, words.join(" ")),
            _ => (0, 0, String::new()),
        };
        let kind = format!("{:?}", row.kind);
        let kind = kind.split([' ', '(']).next().unwrap();
        let applies = format!("{:?}", row.applies);
        println!(
            "{}",
            json!([
                row.key,
                kind,
                low,
                high,
                words,
                row.summary,
                row.detail,
                applies
            ])
        );
    }
}

fn tell(path: &Path, start: &Value) -> Value {
    let text = std::fs::read_to_string(path).unwrap();
    let loaded = match parse_with_defaults(&text, path) {
        Ok(config) => {
            let mut changed = serde_json::Map::new();
            differ(
                start,
                &serde_json::to_value(config).unwrap(),
                "",
                &mut changed,
            );
            json!({"ok": changed})
        }
        Err(error) => json!({"error": short(&error.to_string())}),
    };
    let checked = match check::check(&text, path) {
        Ok(report) => Value::from_iter(report.findings.iter().map(|one| {
            let is_warning = one.severity == check::Severity::Warning;
            json!([
                one.path,
                one.fault.label(),
                short(&one.message),
                one.origin(),
                is_warning
            ])
        })),
        Err(error) => json!(error.to_string()),
    };
    let set_by = match merged_config_with_provenance(&text, path) {
        Ok((_, provenance)) => Value::from_iter(
            provenance
                .keys
                .iter()
                .filter(|(_, origin)| origin.layer > 0)
                .map(|(key, origin)| match &origin.elements {
                    Some(parts) if parts.iter().any(|part| *part != origin.layer) => {
                        json!([key, origin.layer, parts])
                    }
                    _ => json!([key, origin.layer]),
                }),
        ),
        Err(_) => Value::Null,
    };
    let edits = text.lines().filter_map(|line| line.strip_prefix("#: "));
    let edits: Vec<Value> = edits.map(|line| edited(&text, path, line)).collect();
    json!([loaded, checked, set_by, edits])
}

/// `#: KEY = TEXT` in a config sets the key as `phux config set` does, and
/// `#: KEY` takes it out.
fn edited(text: &str, path: &Path, line: &str) -> Value {
    let (key, input) = line.split_once(" = ").unwrap_or((line, ""));
    let kind = CATALOG
        .iter()
        .find(|row| row.key == key)
        .map(|row| row.kind);
    let edit = match (input, kind) {
        ("", _) => Ok(Edit::Unset),
        (input, kind) => parse_input(kind.unwrap_or(SettingKind::Text), input),
    };
    let edit = match edit {
        Ok(edit) => edit,
        Err(why) => return json!([line, "error", why]),
    };
    match apply_edit(text, key, edit, path) {
        Ok(done) => json!([line, "text", without_edits(&done.text), done.line]),
        Err(error) => json!([line, "error", error.to_string()]),
    }
}

/// `text` without the lines that name the edits, which are the same in each.
fn without_edits(text: &str) -> String {
    let rest = text.split_inclusive('\n');
    rest.filter(|line| !line.starts_with("#: ")).collect()
}

/// `message` without the list of every key that there is.
fn short(message: &str) -> &str {
    message.split(", expected one of").next().unwrap_or(message)
}

/// The leaves of `now` that `start` has not, and `null` for those that are gone.
fn differ(start: &Value, now: &Value, at: &str, out: &mut serde_json::Map<String, Value>) {
    match (start, now) {
        (Value::Object(old), Value::Object(new)) if !new.is_empty() => {
            for (key, value) in new {
                let path = if at.is_empty() {
                    key.clone()
                } else {
                    format!("{at}/{key}")
                };
                differ(old.get(key).unwrap_or(&Value::Null), value, &path, out);
            }
            for key in old.keys().filter(|key| !new.contains_key(*key)) {
                let path = if at.is_empty() {
                    key.clone()
                } else {
                    format!("{at}/{key}")
                };
                out.insert(path, Value::Null);
            }
        }
        _ if start != now => {
            out.insert(at.to_owned(), now.clone());
        }
        _ => {}
    }
}
