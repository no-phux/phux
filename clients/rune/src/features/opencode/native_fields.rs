//! Native `UITextInput` target binding for OpenCode's `session-view` controls:
//! the prompt composer (`"prompt"`) and text-bearing question inputs
//! (`"q-input"`).
//!
//! Every target carries the full source identity (connection tuple, transcript
//! store source id, writable resource, native session id, endpoint URL, and
//! question request/field key when applicable) and edits `session-view`'s own
//! `TextEdit` in place with no second store. Stale, read-only, busy,
//! minimized, or replaced targets fail closed without falling back to a
//! terminal.

use std::collections::HashSet;

use phux_protocol::ids::ResourceId;
use rune::{Key, KeyEvent, TextEdit, Tx};
use session_view::TimelineHost as _;
use session_view::composer::ComposerHost as _;
use session_view::dock::{self, DockHost as _};
use session_view::pickers::PickerHost as _;

use super::compose;
use crate::desk::Desk;
use crate::desk::native_input::{IDLE_FIELD_FOCUS, connection_key, feature_input_allowed};

/// `session_view::composer` prompt editor key.
pub(super) const PROMPT_KEY: &str = "prompt";
/// `session_view::dock::question` custom-answer editor key.
pub(super) const QUESTION_INPUT_KEY: &str = "q-input";

/// Which `session-view` text control a native responder is bound to.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Slot {
    Prompt,
    Question {
        form_id: String,
        field_key: String,
        tab: usize,
    },
}

/// Qualified writable front of an OpenCode pane.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Front {
    connection: String,
    source_id: u64,
    resource: ResourceId,
    native_id: String,
    endpoint: String,
}

/// Source-qualified handle for a bound OpenCode `UITextInput` field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NativeField {
    connection: String,
    source_id: u64,
    resource: ResourceId,
    native_id: String,
    endpoint: String,
    slot: Slot,
}

impl NativeField {
    pub(super) fn identity(&self) -> String {
        match &self.slot {
            Slot::Prompt => format!(
                "opencode:{}:{}:{}:{}:prompt",
                self.source_id, self.resource, self.native_id, self.endpoint
            ),
            Slot::Question {
                form_id,
                field_key,
                tab,
            } => format!(
                "opencode:{}:{}:{}:{}:question:{form_id}:{tab}:{field_key}",
                self.source_id, self.resource, self.native_id, self.endpoint
            ),
        }
    }

    pub(super) const fn label(&self) -> &'static str {
        match self.slot {
            Slot::Prompt => "OpenCode prompt",
            Slot::Question { .. } => "OpenCode answer",
        }
    }

    pub(super) const fn multiline(&self) -> bool {
        // Both session-view's prompt composer and question custom-answer field
        // are multiline textareas where Return inserts a newline on phones.
        matches!(self.slot, Slot::Prompt | Slot::Question { .. })
    }
}

/// Whether phux's own ACP question panel stands in place of `session-view`'s
/// composer/dock for resource `id`.
fn acp_question_active(desk: &Desk, id: &ResourceId) -> bool {
    if desk.inbox.open {
        return false;
    }
    let Some(topology) = desk.connection.topology.as_ref() else {
        return false;
    };
    let Some(terminal) = topology
        .agent_sessions
        .iter()
        .find(|agent| &agent.id == id)
        .and_then(|agent| agent.parent.as_ref())
    else {
        return false;
    };
    desk.inbox
        .questions
        .views
        .get(terminal)
        .is_some_and(|(session, view)| {
            session == id && view.connected && !view.questions.is_empty()
        })
}

/// The currently shown writable OpenCode front, if it holds an active endpoint
/// and is not obscured by an ACP question panel or picker overlay.
fn qualified_front(desk: &Desk, connection: &str) -> Option<Front> {
    let resource = compose::writable_front(desk)?.clone();
    if desk.shown_resource() != Some(&resource) {
        return None;
    }
    let oc = &desk.features.opencode;
    let native_id = oc
        .active
        .as_deref()
        .filter(|id| !id.trim().is_empty())?
        .to_owned();
    oc.live.writer(&resource)?;
    let endpoint = oc.live.url(&resource)?.to_owned();
    if acp_question_active(desk, &resource) || desk.pickers().open().is_some() {
        return None;
    }
    Some(Front {
        connection: connection.to_owned(),
        source_id: desk.transcript_source_id(),
        resource,
        native_id,
        endpoint,
    })
}

/// The active question dock's focused custom-answer field, reusing upstream
/// `dock::question::can_insert_text` while rejecting minimized Classic docks
/// and preset-only questions.
fn active_question_field(desk: &Desk) -> Option<(String, String, usize)> {
    if !dock::question::can_insert_text(desk) {
        return None;
    }
    let form = dock::question::asking(desk)?;
    if dock::question::classic(desk) && desk.dock().minimized {
        return None;
    }
    let tab = focused_question_tab(desk, &form)?;
    let field = form.fields.get(tab)?;
    if !dock::question::has_custom(field) {
        return None;
    }
    Some((form.id, field.key.clone(), tab))
}

fn focused_question_tab(desk: &Desk, form: &dock::question::Form) -> Option<usize> {
    let clamped = desk.dock().tab.min(form.fields.len().saturating_sub(1));
    let is_focused = |tab: usize| {
        let key = format!("{}/{}", form.id, form.fields[tab].key);
        desk.dock().typed.get(&key).is_some_and(|edit| edit.focused)
    };
    if is_focused(clamped) {
        Some(clamped)
    } else if clamped != 0 && is_focused(0) {
        Some(0)
    } else {
        None
    }
}

/// Resolve widget `key` against a supplied qualified `front`.
fn resolve_on_front(desk: &Desk, front: &Front, key: &str) -> Option<NativeField> {
    let slot = match key {
        PROMPT_KEY => {
            if dock::shown(desk).is_some() || !desk.composer_edit().focused {
                return None;
            }
            Slot::Prompt
        }
        QUESTION_INPUT_KEY => {
            let (form_id, field_key, tab) = active_question_field(desk)?;
            Slot::Question {
                form_id,
                field_key,
                tab,
            }
        }
        _ => return None,
    };
    Some(NativeField {
        connection: front.connection.clone(),
        source_id: front.source_id,
        resource: front.resource.clone(),
        native_id: front.native_id.clone(),
        endpoint: front.endpoint.clone(),
        slot,
    })
}

/// Resolve a focused textbox `key` to an OpenCode native field.
pub(super) fn resolve(desk: &Desk, key: &str, connection: &str) -> Option<NativeField> {
    if !feature_input_allowed(desk) {
        return None;
    }
    let front = qualified_front(desk, connection)?;
    resolve_on_front(desk, &front, key)
}

/// The currently focused OpenCode text field, for phone accessory routing.
/// Returns `None` while a permission-only dock or preset option list has focus.
pub(super) fn active(desk: &Desk, connection: &str) -> Option<NativeField> {
    if !feature_input_allowed(desk) {
        return None;
    }
    let front = qualified_front(desk, connection)?;
    if dock::shown(desk).is_some() {
        resolve_on_front(desk, &front, QUESTION_INPUT_KEY)
    } else {
        resolve_on_front(desk, &front, PROMPT_KEY)
    }
}

/// Whether an OpenCode text field (prompt or question custom answer, never a
/// permission-only dock) currently holds editing focus.
pub(super) fn focused(desk: &Desk) -> bool {
    let connection = connection_key(desk);
    active(desk, &connection).is_some()
}

/// Verify that a previously captured `owner` still matches the exact live
/// writable front, connection, store, endpoint, and control slot.
fn matches_current(desk: &Desk, owner: &NativeField) -> bool {
    if !feature_input_allowed(desk) {
        return false;
    }
    let connection = connection_key(desk);
    let Some(front) = qualified_front(desk, &connection) else {
        return false;
    };
    if front.connection != owner.connection
        || front.source_id != owner.source_id
        || front.resource != owner.resource
        || front.native_id != owner.native_id
        || front.endpoint != owner.endpoint
    {
        return false;
    }
    match &owner.slot {
        Slot::Prompt => dock::shown(desk).is_none(),
        Slot::Question {
            form_id,
            field_key,
            tab,
        } => active_question_field(desk).is_some_and(|(id, key, cur_tab)| {
            id == *form_id && key == *field_key && cur_tab == *tab
        }),
    }
}

pub(super) fn edit<'a>(desk: &'a Desk, owner: &NativeField) -> Option<&'a TextEdit> {
    if !matches_current(desk, owner) {
        return None;
    }
    match &owner.slot {
        Slot::Prompt => Some(desk.composer_edit()),
        Slot::Question {
            form_id, field_key, ..
        } => {
            let k = format!("{form_id}/{field_key}");
            desk.dock().typed.get(&k)
        }
    }
}

pub(super) fn edit_mut<'a>(desk: &'a mut Desk, owner: &NativeField) -> Option<&'a mut TextEdit> {
    if !matches_current(desk, owner) {
        return None;
    }
    match &owner.slot {
        Slot::Prompt => Some(desk.composer_edit_mut()),
        Slot::Question {
            form_id, field_key, ..
        } => Some(desk.dock_mut().typed_mut(form_id, field_key)),
    }
}

/// Cancel transient IME preedit (and optionally blur) on `native_id`'s prompt
/// draft without allocating a draft entry or touching any other session.
fn clear_prompt_draft(desk: &mut Desk, native_id: &str, blur: bool) -> bool {
    let prev = desk.features.opencode.active.take();
    let spare_ptr: *const TextEdit = desk.composer_edit();
    desk.features.opencode.active = Some(native_id.to_owned());
    let is_session_draft = !std::ptr::eq(desk.composer_edit(), spare_ptr);
    let cleared = if is_session_draft
        && (desk.composer_edit().is_composing() || (blur && desk.composer_edit().focused))
    {
        let edit = desk.composer_edit_mut();
        edit.cancel_composition();
        if blur {
            edit.focused = false;
        }
        true
    } else {
        false
    };
    desk.features.opencode.active = prev;
    cleared
}

/// Lifecycle-only preedit cleanup for a captured target, even after it stops
/// being editable, without touching any replacement connection/store or
/// different session/request.
pub(super) fn cancel_composition(desk: &mut Desk, owner: &NativeField) {
    if desk.transcript_source_id() != owner.source_id {
        return;
    }
    match &owner.slot {
        Slot::Prompt => {
            let blur = desk.features.opencode.active.as_deref() != Some(owner.native_id.as_str());
            clear_prompt_draft(desk, &owner.native_id, blur);
        }
        Slot::Question {
            form_id, field_key, ..
        } => {
            let k = format!("{form_id}/{field_key}");
            if let Some(edit) = desk.dock_mut().typed.get_mut(&k) {
                edit.cancel_composition();
            }
        }
    }
}

/// Notify `session-view` after a native edit changed the bound `TextEdit`.
pub(super) fn changed(desk: &mut Desk, owner: &NativeField, tx: &mut Tx) {
    if !matches_current(desk, owner) {
        return;
    }
    match &owner.slot {
        Slot::Prompt => desk.composer_on_change(tx),
        Slot::Question {
            form_id, field_key, ..
        } => {
            let k = format!("{form_id}/{field_key}");
            let saved = desk.dock().typed.get(&k).cloned();
            if saved.as_ref().is_some_and(|edit| !edit.text.is_empty())
                && let Some(edit) = dock::question::active_input_mut(desk)
                && let Some(saved) = saved
                && edit.text != saved.text
            {
                *edit = saved;
            }
        }
    }
}

/// Navigation/Escape handling for a native field key before `Field::edit_key`.
///
/// Return is left to `Field::edit_key` (multiline newline insertion), never
/// submitting a prompt or approving a permission.
pub(super) fn key(desk: &mut Desk, owner: &NativeField, event: &KeyEvent, tx: &mut Tx) -> bool {
    if !matches_current(desk, owner) {
        // Stale target: consume so generic edit_key/submit cannot touch state.
        return true;
    }
    if event.key != Key::Escape {
        return false;
    }
    match &owner.slot {
        Slot::Prompt => {
            let edit = desk.composer_edit_mut();
            edit.cancel_composition();
            edit.focused = false;
            tx.blur();
        }
        Slot::Question {
            form_id, field_key, ..
        } => {
            let k = format!("{form_id}/{field_key}");
            if let Some(edit) = desk.dock_mut().typed.get_mut(&k) {
                edit.cancel_composition();
                edit.focused = false;
            }
            if desk.native.is_some() {
                tx.focus(IDLE_FIELD_FOCUS, false);
            } else {
                tx.blur();
            }
        }
    }
    true
}

/// Blur and cancel preedit on every OpenCode text field while preserving
/// committed draft text (used by the phone accessory's Done control).
pub(super) fn blur(desk: &mut Desk) {
    let mut sessions: Vec<String> = desk.features.opencode.sessions.keys().cloned().collect();
    if let Some(active) = desk.features.opencode.active.clone()
        && !sessions.iter().any(|id| id == &active)
    {
        sessions.push(active);
    }
    for session in sessions {
        clear_prompt_draft(desk, &session, true);
    }
    let prev = desk.features.opencode.active.take();
    if desk.composer_edit().focused || desk.composer_edit().is_composing() {
        let edit = desk.composer_edit_mut();
        edit.cancel_composition();
        edit.focused = false;
    }
    desk.features.opencode.active = prev;
    for edit in desk.dock_mut().typed.values_mut() {
        edit.cancel_composition();
        edit.focused = false;
    }
}

/// Live question storage key that may legitimately retain focus right now.
fn mounted_question_key(desk: &Desk, mounted: &HashSet<String>) -> Option<String> {
    if !mounted.contains(QUESTION_INPUT_KEY) || !feature_input_allowed(desk) {
        return None;
    }
    let connection = connection_key(desk);
    qualified_front(desk, &connection)?;
    let (form_id, field_key, _) = active_question_field(desk)?;
    Some(format!("{form_id}/{field_key}"))
}

/// Active native session id whose prompt may legitimately retain focus right now.
fn mounted_prompt_session(desk: &Desk, mounted: &HashSet<String>) -> Option<String> {
    if !mounted.contains(PROMPT_KEY) || !feature_input_allowed(desk) || dock::shown(desk).is_some()
    {
        return None;
    }
    let connection = connection_key(desk);
    let front = qualified_front(desk, &connection)?;
    Some(front.native_id)
}

/// Whether any OpenCode text field holds focus or preedit while unmounted.
pub(super) fn needs_retire_unmounted(desk: &Desk, mounted: &HashSet<String>) -> bool {
    let live_question = mounted_question_key(desk, mounted);
    if desk.dock().typed.iter().any(|(k, edit)| {
        (edit.focused || edit.is_composing()) && live_question.as_deref() != Some(k.as_str())
    }) {
        return true;
    }
    let live_prompt = mounted_prompt_session(desk, mounted);
    let active_edit = desk.composer_edit();
    (active_edit.focused || active_edit.is_composing())
        && (live_prompt.is_none() || desk.features.opencode.active != live_prompt)
}

/// Clear focus and preedit on any OpenCode text field whose widget is no
/// longer mounted, preserving committed draft text.
pub(super) fn retire_unmounted(desk: &mut Desk, mounted: &HashSet<String>) -> bool {
    let live_question = mounted_question_key(desk, mounted);
    let mut retired = false;
    for (k, edit) in &mut desk.dock_mut().typed {
        if (edit.focused || edit.is_composing()) && live_question.as_deref() != Some(k.as_str()) {
            edit.focused = false;
            edit.cancel_composition();
            retired = true;
        }
    }
    let live_prompt = mounted_prompt_session(desk, mounted);
    let mut sessions: Vec<String> = desk.features.opencode.sessions.keys().cloned().collect();
    if let Some(active) = desk.features.opencode.active.clone()
        && !sessions.iter().any(|id| id == &active)
    {
        sessions.push(active);
    }
    for session in sessions {
        if live_prompt.as_deref() != Some(session.as_str()) {
            retired |= clear_prompt_draft(desk, &session, true);
        }
    }
    let prev = desk.features.opencode.active.take();
    if desk.composer_edit().focused || desk.composer_edit().is_composing() {
        let edit = desk.composer_edit_mut();
        edit.focused = false;
        edit.cancel_composition();
        retired = true;
    }
    desk.features.opencode.active = prev;
    retired
}

#[cfg(test)]
mod tests;
