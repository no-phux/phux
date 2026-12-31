//! `phux config settings`, `set` and `unset`: the settings catalogue, and one
//! edit to the user's own file. Local only: it never dials a server.

use std::path::Path;
use std::process::ExitCode;

use phux_config::LayerSource;
use phux_config::loader::config_path;
use phux_config::settings::{
    Applies, Edit, SettingKind, SettingSection, SettingSpec, SettingsSnapshot, parse_input,
    render_value, write_edit,
};
use phux_config::vocab::did_you_mean;
use serde_json::{Value, json};

use crate::commands::json_err::{Refusal, codes};

pub(super) fn list(json: bool) -> ExitCode {
    let path = config_path();
    let snapshot = match SettingsSnapshot::read(&path) {
        Ok(snapshot) => snapshot,
        Err(err) => return invalid(json, err.to_string()),
    };
    if json {
        let settings: Vec<Value> = specs().map(|spec| row(&snapshot, spec)).collect();
        return crate::output::json(&json!({
            "schema_version": 1,
            "config": path,
            "settings": settings,
        }));
    }
    let width = specs().map(|spec| spec.key.len()).max().unwrap_or(0);
    outln!("{:<width$}  {:<8}  VALUE", "KEY", "SET BY");
    for spec in specs() {
        let (by, _) = origin(&snapshot, spec);
        let value = shown(effective(&snapshot, spec));
        outln!("{:<width$}  {by:<8}  {value}", spec.key);
    }
    ExitCode::SUCCESS
}

pub(super) fn set(key: &str, value: &str, json: bool) -> ExitCode {
    let spec = match find(key) {
        Ok(spec) => spec,
        Err(message) => return usage(json, message),
    };
    let value = value.trim();
    if value.is_empty() && !spec.kind.accepts_unset() {
        return usage(
            json,
            format!("{key} cannot be empty; `phux config unset {key}` takes your value away"),
        );
    }
    match parse_input(spec.kind, value) {
        Ok(edit) => write(spec, edit, json),
        Err(message) => usage(json, format!("{key}: {message}")),
    }
}

pub(super) fn unset(key: &str, json: bool) -> ExitCode {
    match find(key) {
        Ok(spec) => write(spec, Edit::Unset, json),
        Err(message) => usage(json, message),
    }
}

fn write(spec: &SettingSpec, edit: Edit, json: bool) -> ExitCode {
    let path = config_path();
    let written = write_edit(&path, spec.key, edit)
        .and_then(|outcome| Ok((SettingsSnapshot::load(&outcome.text, &path)?, outcome)));
    let (snapshot, outcome) = match written {
        Ok(written) => written,
        // A file that loads as it stands was refused for the new value.
        Err(err) if SettingsSnapshot::read(&path).is_ok() => return usage(json, err.to_string()),
        Err(err) => return invalid(json, err.to_string()),
    };
    let mut when = if spec.section == SettingSection::Rune {
        "The desktop app applies it by itself.".to_owned()
    } else {
        when(spec.applies).to_owned()
    };
    if let Some(unused) = snapshot.unused_at(spec.key) {
        when = format!("{when} It {}.", unused.message());
    }
    if json {
        return crate::output::json(&json!({
            "schema_version": 1,
            "config": path,
            "setting": row(&snapshot, spec),
            "previous": outcome.previous.as_ref().map(|value| previous(spec.kind, value)),
            "line": outcome.line,
            "message": when,
        }));
    }
    let value = shown(effective(&snapshot, spec));
    match origin(&snapshot, spec) {
        (_, Some(layer)) => outln!("{} = {value} (set by {})", spec.key, layer.display()),
        _ => outln!("{} = {value} (shipped default)", spec.key),
    }
    outln!("{when}");
    ExitCode::SUCCESS
}

/// What the file held, as `phux config set` takes it back. `font-family` may
/// be a list there, and only a command is read as words.
fn previous(kind: SettingKind, value: &toml::Value) -> String {
    match value.as_array() {
        Some(names) if kind != SettingKind::Argv => {
            let names: Vec<&str> = names.iter().filter_map(toml::Value::as_str).collect();
            names.join(", ")
        }
        _ => render_value(Some(value)),
    }
}

/// Every setting, in the order the Settings page shows them.
fn specs() -> impl Iterator<Item = &'static SettingSpec> {
    SettingSection::ALL
        .iter()
        .flat_map(|section| section.specs())
}

fn find(key: &str) -> Result<&'static SettingSpec, String> {
    specs().find(|spec| spec.key == key).ok_or_else(|| {
        let keys: Vec<&str> = specs().map(|spec| spec.key).collect();
        let hint = did_you_mean(key, &keys)
            .map_or_else(String::new, |near| format!("; did you mean `{near}`?"));
        format!("no setting is called `{key}`{hint}")
    })
}

/// One setting as JSON. Values are the text `phux config set` takes back.
fn row(snapshot: &SettingsSnapshot, spec: &SettingSpec) -> Value {
    let (kind, choices, range) = shape(spec.kind);
    let (origin, layer) = origin(snapshot, spec);
    json!({
        "key": spec.key,
        "section": spec.section.table(),
        "title": spec.section.title(),
        "kind": kind,
        "optional": spec.kind.accepts_unset(),
        "choices": choices,
        "min": range.map(|(min, _)| min),
        "max": range.map(|(_, max)| max),
        "summary": spec.summary,
        "detail": spec.detail,
        "applies": applies_word(spec.applies),
        "value": effective(snapshot, spec),
        "default": default(snapshot, spec),
        "origin": origin,
        "layer": layer,
    })
}

/// The value the setting has: a theme slot nobody set has its default colour.
fn effective(snapshot: &SettingsSnapshot, spec: &SettingSpec) -> Option<String> {
    match snapshot.value_at(spec.key) {
        Some(value) => Some(render_value(Some(value))),
        None if spec.section == SettingSection::Theme => default(snapshot, spec),
        None => None,
    }
}

fn default(snapshot: &SettingsSnapshot, spec: &SettingSpec) -> Option<String> {
    if spec.section == SettingSection::Theme {
        return slot_default(spec.leaf());
    }
    snapshot
        .default_at(spec.key)
        .map(|value| render_value(Some(value)))
}

/// The house look's colour for a `[theme]` slot, on a dark terminal.
fn slot_default(slot: &str) -> Option<String> {
    let roles = phux_design::Roles::house(phux_design::Mode::Dark);
    let colour = match slot {
        "shadow" => return Some("reset".to_owned()),
        "accent" | "action" | "divider_focus" | "pane_title_focus" => roles.emphasis(),
        "text" | "title" | "chord" => roles.text.text,
        "dim" | "section_header" | "pane_title" => roles.text.dim,
        "border" | "divider" | "sidebar_section" => roles.text.faint,
        "surface" => roles.layer.sidebar,
        "selection_fg" => roles.selection.fg,
        "selection_bg" => roles.selection.bg,
        "attention" | "agent_blocked" => roles.status.needs_you,
        "error" | "agent_failed" => roles.status.failed,
        "agent_idle" => roles.status.idle,
        "agent_working" => roles.status.working,
        "agent_done" => roles.status.done,
        _ => return None,
    };
    Some(format!("#{:02x}{:02x}{:02x}", colour.r, colour.g, colour.b))
}

fn shown(value: Option<String>) -> String {
    value.unwrap_or_else(|| render_value(None))
}

/// Who set the setting, and the file they set it in.
fn origin<'s>(
    snapshot: &'s SettingsSnapshot,
    spec: &SettingSpec,
) -> (&'static str, Option<&'s Path>) {
    match snapshot.origin_at(spec.key) {
        Some(LayerSource::User(path)) => ("user", Some(path)),
        Some(LayerSource::Extended(path)) => ("extends", Some(path)),
        Some(LayerSource::Defaults) | None => ("default", None),
    }
}

type Shape = (
    &'static str,
    Option<&'static [&'static str]>,
    Option<(i64, i64)>,
);

/// The kind's name, its choices, and its limits.
fn shape(kind: SettingKind) -> Shape {
    match kind {
        SettingKind::Bool | SettingKind::OptionalBool => ("bool", None, None),
        SettingKind::Integer { min, max } | SettingKind::OptionalInteger { min, max } => {
            ("integer", None, Some((min, max)))
        }
        SettingKind::Text | SettingKind::OptionalText | SettingKind::OptionalSound => {
            ("text", None, None)
        }
        SettingKind::OptionalNumber { min, max } => {
            ("number", None, Some((min.into(), max.into())))
        }
        SettingKind::Choice(choices) | SettingKind::OptionalChoice(choices) => {
            ("choice", Some(choices), None)
        }
        SettingKind::Argv => ("command", None, None),
        SettingKind::Chord => ("chord", None, None),
        SettingKind::Color => ("color", None, None),
    }
}

const fn applies_word(applies: Applies) -> &'static str {
    match applies {
        Applies::LiveReload => "reload",
        Applies::NextAttach => "next-attach",
        Applies::NextSpawn => "next-start",
    }
}

const fn when(applies: Applies) -> &'static str {
    match applies {
        Applies::LiveReload => "Run `phux config reload` for running clients to apply it.",
        Applies::NextAttach => "Each client applies it on its next attach.",
        Applies::NextSpawn => "The server applies it on its next start.",
    }
}

fn usage(json: bool, message: String) -> ExitCode {
    Refusal::new(
        codes::USAGE_ERROR,
        message,
        "`phux config settings` lists every setting; nothing was changed",
        2,
    )
    .emit(json)
}

fn invalid(json: bool, message: String) -> ExitCode {
    Refusal::new(
        codes::INVALID_CONFIG,
        message,
        "run `phux config check`; nothing was changed",
        1,
    )
    .emit(json)
}

#[cfg(test)]
mod tests {
    use phux_config::theme_slots::{is_color, slot_names};

    /// `phux config` says what a colour is when nobody set it, for each one.
    #[test]
    fn every_colour_slot_has_a_default() {
        for slot in slot_names() {
            let colour = super::slot_default(slot);
            assert!(
                colour.as_deref().is_some_and(is_color),
                "{slot}: {colour:?}"
            );
        }
    }
}
