//! Native `UITextInput` binding for OpenCode `session-view` prompt (`"prompt"`)
//! and custom-answer question (`"q-input"`) controls.
//!
//! Targets carry full source identity (connection tuple, transcript source id,
//! writable resource, native session id, endpoint URL + connection generation,
//! and question form generation/hash/field key) and edit `session-view`'s own
//! `TextEdit` in place with no second store. Stale, disconnected, terminal,
//! read-only, busy, minimized, ambiguous, or replaced targets fail closed with
//! no terminal fallback.

use std::collections::HashSet;

use opencode_kit::model::FieldKind;
use phux_protocol::ids::ResourceId;
use rune::{Key, KeyEvent, TextEdit, Tx};
use session_view::TimelineHost as _;
use session_view::composer::ComposerHost as _;
use session_view::dock::{self, DockHost as _};
use session_view::pickers::{Kind, PickerHost as _};

mod drafts;

pub(super) use drafts::{blur, cancel_composition, needs_retire_unmounted, retire_unmounted};

use super::compose;
use crate::desk::Desk;
use crate::desk::native_input::{
    IDLE_FIELD_FOCUS, connection_key, feature_input_allowed, live_client_current,
};

/// `session_view::composer` prompt editor key.
pub(super) const PROMPT_KEY: &str = "prompt";
const SEARCH_KEY: &str = "picker-search";
/// `session_view::dock::question` custom-answer editor key.
pub(super) const QUESTION_INPUT_KEY: &str = "q-input";
/// Custom-answer entry controls that enable `q-input`'s `TextEdit` on press.
const QUESTION_ENTRY_KEYS: [&str; 2] = ["q-custom", "q-custom-mark"];

/// Which `session-view` text control a native responder is bound to.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Slot {
    Prompt,
    ModelSearch(u64),
    Question {
        form_id: String,
        form_gen: u64,
        form_hash: u64,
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
    conn_generation: u64,
}

/// Source-qualified handle for a bound OpenCode `UITextInput` field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NativeField {
    front: Front,
    slot: Slot,
}

impl NativeField {
    pub(super) fn identity(&self) -> String {
        let Front {
            source_id,
            resource,
            native_id,
            endpoint,
            conn_generation,
            ..
        } = &self.front;
        let prefix =
            format!("opencode:{source_id}:{resource}:{native_id}:{endpoint}:{conn_generation}");
        match &self.slot {
            Slot::Prompt => format!("{prefix}:prompt"),
            Slot::ModelSearch(visit) => format!("{prefix}:model-search:{visit}"),
            Slot::Question {
                form_id,
                form_gen,
                form_hash,
                field_key,
                tab,
            } => format!("{prefix}:question:{form_id}:{form_gen}:{form_hash}:{tab}:{field_key}"),
        }
    }

    pub(super) const fn label(&self) -> &'static str {
        match self.slot {
            Slot::Prompt => "OpenCode prompt",
            Slot::ModelSearch(_) => "Search models",
            Slot::Question { .. } => "OpenCode answer",
        }
    }

    pub(super) const fn multiline(&self) -> bool {
        // Both session-view's prompt composer and question custom-answer field
        // are multiline textareas where Return inserts a newline on phones.
        matches!(self.slot, Slot::Prompt | Slot::Question { .. })
    }
}

/// Deterministic structural fingerprint for a question form (no credentials or
/// typed user text).
fn form_fingerprint(id: &str, fields: &[opencode_kit::model::Field]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mix = |hash: &mut u64, bytes: &[u8]| {
        for &b in bytes {
            *hash = (*hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
        *hash = (*hash ^ 0xff).wrapping_mul(0x0100_0000_01b3);
    };
    mix(&mut hash, id.as_bytes());
    for field in fields {
        mix(&mut hash, field.key.as_bytes());
        mix(&mut hash, field.title.as_bytes());
        mix(&mut hash, field.description.as_bytes());
        let kind_tag: u8 = match field.kind {
            FieldKind::Text => 1,
            FieldKind::Multi => 2,
            FieldKind::Boolean => 3,
            FieldKind::Number => 4,
        };
        mix(
            &mut hash,
            &[kind_tag, u8::from(field.custom), u8::from(field.required)],
        );
        for opt in &field.options {
            mix(&mut hash, opt.value.as_bytes());
            mix(&mut hash, opt.label.as_bytes());
            mix(&mut hash, opt.description.as_bytes());
        }
    }
    hash
}

/// Pre-poll source guard: rejects absent/terminal clients, unobserved client
/// epoch or `HELLO` changes, and unobserved machine switches.
fn live_source_valid(desk: &Desk) -> bool {
    if !live_client_current(desk) {
        return false;
    }
    let Some(client) = desk.connection.client.as_ref() else {
        return false;
    };
    let live_server = client.server().map(|info| info.id);
    let oc = &desk.features.opencode;
    if !oc.live.matches_source(client, live_server.as_deref()) {
        return false;
    }
    let current_machine = (desk.machine_generation(), desk.machines.current.clone());
    oc.machine
        .as_ref()
        .is_none_or(|held| held == &current_machine)
}

/// Currently shown writable OpenCode front when its client is live/current and
/// no ACP panel or picker overlay obscures it.
fn qualified_front(desk: &Desk, connection: &str) -> Option<Front> {
    if desk.pickers().open().is_some() {
        return None;
    }
    source_front(desk, connection)
}

fn source_front(desk: &Desk, connection: &str) -> Option<Front> {
    if !live_source_valid(desk) {
        return None;
    }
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
    let conn_generation = oc.live.conn_generation(&resource)?;
    if compose::acp_showing(desk, &resource).is_some() {
        return None;
    }
    Some(Front {
        connection: connection.to_owned(),
        source_id: desk.transcript_source_id(),
        resource,
        native_id,
        endpoint,
        conn_generation,
    })
}

/// The active question dock's exact, unambiguous focused custom-answer slot,
/// reusing upstream `dock::question::can_insert_text` while rejecting minimized
/// Classic docks, preset-only questions, duplicate field keys, and multi-tab
/// focus ambiguity.
fn active_question_field(desk: &Desk) -> Option<Slot> {
    if !dock::question::can_insert_text(desk) {
        return None;
    }
    let form = dock::question::asking(desk)?;
    if dock::question::classic(desk) && desk.dock().is_minimized(&form.id) {
        return None;
    }
    let tab = unique_focused_question_tab(desk, &form)?;
    let field = form.fields.get(tab)?;
    if !dock::question::has_custom(field) {
        return None;
    }
    let duplicate_key = form
        .fields
        .iter()
        .filter(|other| other.key == field.key)
        .count()
        != 1;
    if duplicate_key {
        return None;
    }
    let form_gen = desk.features.opencode.compose.form_generation(&form.id);
    let form_hash = form_fingerprint(&form.id, &form.fields);
    Some(Slot::Question {
        form_id: form.id,
        form_gen,
        form_hash,
        field_key: field.key.clone(),
        tab,
    })
}

/// Sole focused tab in `form`, failing closed on 0 or >= 2 focused tabs.
fn unique_focused_question_tab(desk: &Desk, form: &dock::question::Form) -> Option<usize> {
    let mut focused = form.fields.iter().enumerate().filter_map(|(tab, field)| {
        let key = format!("{}/{}", form.id, field.key);
        desk.dock()
            .typed
            .get(&key)
            .is_some_and(|edit| edit.focused)
            .then_some(tab)
    });
    let tab = focused.next()?;
    focused.next().is_none().then_some(tab)
}

/// Resolve widget `key` against a supplied qualified `front`.
fn resolve_on_front(desk: &Desk, front: Front, key: &str) -> Option<NativeField> {
    let slot = match key {
        PROMPT_KEY => {
            if dock::shown(desk).is_some() || !desk.composer_edit().focused {
                return None;
            }
            Slot::Prompt
        }
        QUESTION_INPUT_KEY => active_question_field(desk)?,
        _ => return None,
    };
    Some(NativeField { front, slot })
}

fn model_search(desk: &Desk, connection: &str) -> Option<NativeField> {
    desk.phone.as_ref()?;
    if desk.pickers().open() != Some(Kind::Model)
        || !desk.pickers().search.focused
        || dock::shown(desk).is_some()
        || !feature_input_allowed(desk)
    {
        return None;
    }
    Some(NativeField {
        front: source_front(desk, connection)?,
        slot: Slot::ModelSearch(desk.features.opencode.compose.picks.model_visit),
    })
}

/// Resolve a focused textbox `key` to an OpenCode native field.
pub(super) fn resolve(desk: &Desk, key: &str, connection: &str) -> Option<NativeField> {
    if key == SEARCH_KEY {
        return model_search(desk, connection);
    }
    if !feature_input_allowed(desk) {
        return None;
    }
    let front = qualified_front(desk, connection)?;
    resolve_on_front(desk, front, key)
}

/// The currently focused OpenCode text field, for phone accessory routing.
/// Returns `None` while a permission-only dock or preset option list has focus.
pub(super) fn active(desk: &Desk, connection: &str) -> Option<NativeField> {
    let key = if desk.pickers().open().is_some() {
        SEARCH_KEY
    } else if dock::shown(desk).is_some() {
        QUESTION_INPUT_KEY
    } else {
        PROMPT_KEY
    };
    resolve(desk, key, connection)
}

/// Whether an OpenCode text field (prompt or question custom answer, never a
/// permission-only dock) currently holds editing focus.
pub(super) fn focused(desk: &Desk) -> bool {
    let connection = connection_key(desk);
    active(desk, &connection).is_some()
}

/// Whether the phone's top bar may take the screen over this pane: exactly the
/// writable front's focused prompt holds the keyboard. Higher foreground
/// owners, a shown dock or picker, ACP takeover, a stale source, and the
/// custom-answer field (`q-input`) are not the prompt and stay blocked.
pub(super) fn prompt_navigation_allowed(desk: &Desk) -> bool {
    let connection = connection_key(desk);
    resolve(desk, PROMPT_KEY, &connection).is_some()
}

/// Cancel the admitted prompt's transient composition before the phone page
/// takes the screen, so the runtime's focus-loss handover cannot commit it
/// into the draft. Committed text and focus are left as they are.
pub(super) fn cancel_prompt_composition(desk: &mut Desk) {
    let Some(session) = desk.features.opencode.active.clone() else {
        return;
    };
    let _ = desk
        .features
        .opencode
        .compose
        .clear_draft_input(&session, false);
}

/// Whether `focused` is a custom-answer entry control (`q-custom` or
/// `q-custom-mark`) whose tap enabled `q-input`, so Rune runtime focus should
/// move onto `q-input`. Abstains when not custom, minimized, busy, or stale.
pub(super) fn focus_target(
    desk: &Desk,
    mounted: &HashSet<String>,
    focused: Option<&str>,
) -> Option<&'static str> {
    if !mounted.contains(QUESTION_INPUT_KEY)
        || !focused.is_some_and(|key| QUESTION_ENTRY_KEYS.contains(&key))
        || !feature_input_allowed(desk)
    {
        return None;
    }
    let connection = connection_key(desk);
    qualified_front(desk, &connection)?;
    active_question_field(desk)?;
    Some(QUESTION_INPUT_KEY)
}

/// Poll-time companion to [`focus_target`] for desktop `--phone` and native
/// polls when a custom-answer entry control enabled `q-input`.
pub(super) fn sync_question_focus(desk: &Desk, tx: &mut Tx) {
    if !tx
        .focused()
        .is_some_and(|key| QUESTION_ENTRY_KEYS.contains(&key))
        || !feature_input_allowed(desk)
    {
        return;
    }
    let connection = connection_key(desk);
    if qualified_front(desk, &connection).is_some() && active_question_field(desk).is_some() {
        tx.focus(QUESTION_INPUT_KEY, false);
    }
}

/// Verify that a previously captured `owner` still matches the exact live
/// writable front, connection, store, endpoint generation, and control slot.
fn matches_current(desk: &Desk, owner: &NativeField) -> bool {
    if !feature_input_allowed(desk) {
        return false;
    }
    let connection = connection_key(desk);
    if matches!(owner.slot, Slot::ModelSearch(_)) {
        return model_search(desk, &connection).as_ref() == Some(owner);
    }
    if qualified_front(desk, &connection).as_ref() != Some(&owner.front) {
        return false;
    }
    match &owner.slot {
        Slot::Prompt => dock::shown(desk).is_none(),
        Slot::ModelSearch(_) => false,
        Slot::Question { .. } => active_question_field(desk).as_ref() == Some(&owner.slot),
    }
}

pub(super) fn edit<'a>(desk: &'a Desk, owner: &NativeField) -> Option<&'a TextEdit> {
    if !matches_current(desk, owner) {
        return None;
    }
    match &owner.slot {
        Slot::Prompt => Some(desk.composer_edit()),
        Slot::ModelSearch(_) => Some(&desk.pickers().search),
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
        Slot::ModelSearch(_) => Some(&mut desk.pickers_mut().search),
        Slot::Question {
            form_id, field_key, ..
        } => Some(desk.dock_mut().typed_mut(form_id, field_key)),
    }
}

/// Notify `session-view` after a native edit changed the bound `TextEdit`.
pub(super) fn changed(desk: &mut Desk, owner: &NativeField, tx: &mut Tx) {
    if !matches_current(desk, owner) {
        return;
    }
    match &owner.slot {
        Slot::Prompt => desk.composer_on_change(tx),
        Slot::ModelSearch(_) => desk.pickers_mut().query_changed(),
        Slot::Question {
            form_id, field_key, ..
        } => {
            let k = format!("{form_id}/{field_key}");
            let saved = desk.dock().typed.get(&k).cloned();
            if saved.as_ref().is_some_and(|edit| !edit.text.is_empty())
                && dock::question::active_input_mut(desk).is_some()
                && !dock::question::classic(desk)
                && let Some(saved) = saved
                && let Some(edit) = desk.dock_mut().typed.get_mut(&k)
                && edit.text.is_empty()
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
    if matches!(owner.slot, Slot::ModelSearch(_)) {
        return search_key(desk, event, tx);
    }
    if matches!(owner.slot, Slot::Prompt) && compose::slash::on_key(desk, event, tx) {
        return true;
    }
    if event.key != Key::Escape {
        return false;
    }
    match &owner.slot {
        Slot::ModelSearch(_) => return true,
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

fn search_key(desk: &mut Desk, event: &KeyEvent, tx: &mut Tx) -> bool {
    if desk.pickers().search.is_composing() && matches!(event.key, Key::Enter | Key::Escape) {
        return true;
    }
    desk.picker_key(event, tx)
}

#[cfg(test)]
mod tests;
