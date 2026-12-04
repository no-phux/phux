//! How `--dry-run-input` names what it would do: inputs, grim targets and
//! native steps in words, not Rust syntax.

use phux_client::tree::DocumentInput;

use super::super::surface_grim::Target;

pub(super) const fn yes_no(on: bool) -> &'static str {
    if on { "yes" } else { "no" }
}

/// What a dry run names an input by.
pub(super) const fn input_name(input: &DocumentInput) -> &'static str {
    match input {
        DocumentInput::Navigate { .. } => "navigate",
        DocumentInput::Click { .. } => "click",
        DocumentInput::Type { .. } => "type",
        DocumentInput::Key { .. } => "key",
        DocumentInput::Scroll { .. } => "scroll",
        DocumentInput::Paste { .. } => "paste",
        DocumentInput::CopyClipboard { .. } => "copy clipboard",
        DocumentInput::ClipboardText { .. } => "clipboard text",
        DocumentInput::Activate { .. } => "activate",
        DocumentInput::Drag { .. } => "drag",
        DocumentInput::SelectAll => "select all",
        DocumentInput::CopySelection { .. } => "copy selection",
    }
}

/// What a dry run names a grim target by.
pub(super) fn target_label(target: &Target) -> String {
    match target {
        Target::Display(None) => "every display".to_owned(),
        Target::Display(Some(name)) => format!("display '{name}'"),
        Target::Window(name) => format!("window '{name}'"),
    }
}

/// One native step, as a dry run prints it.
pub(super) fn op_label(op: &super::super::surface_wayland::Op) -> String {
    use super::super::surface_wayland::Op;
    match op {
        Op::Move { x, y, w, h } => format!("move the pointer to {x},{y} of {w}x{h}"),
        Op::Button(true) => "press the left button".to_owned(),
        Op::Button(false) => "release the left button".to_owned(),
        Op::Scroll { dx, dy } => format!("scroll {dx},{dy}"),
        Op::Keys { codes, mods, .. } => {
            format!("press {} key(s) with modifier mask {mods:#x}", codes.len())
        }
    }
}
