//! Draft and preedit lifecycle for OpenCode native `UITextInput` targets:
//! blurring retained drafts, cancelling transient composition, and retiring
//! focus on fields that are no longer mounted. Committed text always stays.

use std::collections::HashSet;

use opencode_kit::model::Pending;
use opencode_pickers::PickerHost as _;
use session_view::TimelineHost as _;
use session_view::dock;
use session_view::dock::DockHost as _;

use super::{
    PROMPT_KEY, QUESTION_INPUT_KEY, Slot, active_question_field, form_fingerprint, qualified_front,
};
use crate::desk::Desk;
use crate::desk::native_input::{connection_key, feature_input_allowed};

/// Lifecycle-only preedit cleanup for a captured target, even after it stops
/// being editable, without touching any replacement connection/store,
/// different session, or reopened form generation.
pub(in crate::features::opencode) fn cancel_composition(
    desk: &mut Desk,
    owner: &super::NativeField,
) {
    if desk.transcript_source_id() != owner.front.source_id {
        return;
    }
    match &owner.slot {
        Slot::Prompt => {
            let blur =
                desk.features.opencode.active.as_deref() != Some(owner.front.native_id.as_str());
            desk.features
                .opencode
                .compose
                .clear_draft_input(&owner.front.native_id, blur);
        }
        Slot::ModelSearch(_) => {
            if super::matches_current(desk, owner) {
                desk.pickers_mut().search.cancel_composition();
            }
        }
        Slot::Question {
            form_id,
            form_gen,
            form_hash,
            field_key,
            ..
        } => {
            let compose = &desk.features.opencode.compose;
            let replaced = compose.pending.iter().any(|p| match p {
                Pending::Form { id, fields, .. } if id == form_id => {
                    compose.request_generation(id) != *form_gen
                        || form_fingerprint(id, fields) != *form_hash
                }
                _ => false,
            });
            if replaced {
                return;
            }
            let k = format!("{form_id}/{field_key}");
            if let Some(edit) = desk.dock_mut().typed.get_mut(&k) {
                edit.cancel_composition();
            }
        }
    }
}

/// Blur and cancel preedit on every OpenCode text field while preserving
/// committed draft text (used by phone Done and desktop `--phone` keyboard
/// toggle).
pub(in crate::features::opencode) fn blur(desk: &mut Desk) {
    blur_search(desk);
    desk.features.opencode.compose.retire_draft_inputs(None);
    for edit in desk.dock_mut().typed.values_mut() {
        edit.cancel_composition();
        edit.focused = false;
    }
}

fn blur_search(desk: &mut Desk) {
    let search = &mut *desk.pickers_mut().search;
    search.cancel_composition();
    search.focused = false;
}

fn stale_search(desk: &Desk, mounted: &HashSet<String>) -> bool {
    let search = &*desk.pickers().search;
    (search.focused || search.is_composing())
        && (!mounted.contains(super::SEARCH_KEY)
            || super::model_search(desk, &connection_key(desk)).is_none())
}

/// Live question storage key that may legitimately retain focus right now.
fn mounted_question_key(desk: &Desk, mounted: &HashSet<String>) -> Option<String> {
    if !mounted.contains(QUESTION_INPUT_KEY) || !feature_input_allowed(desk) {
        return None;
    }
    let connection = connection_key(desk);
    qualified_front(desk, &connection)?;
    let Slot::Question {
        form_id, field_key, ..
    } = active_question_field(desk)?
    else {
        return None;
    };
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
pub(in crate::features::opencode) fn needs_retire_unmounted(
    desk: &Desk,
    mounted: &HashSet<String>,
) -> bool {
    if stale_search(desk, mounted) {
        return true;
    }
    let live_question = mounted_question_key(desk, mounted);
    if desk.dock().typed.iter().any(|(k, edit)| {
        (edit.focused || edit.is_composing()) && live_question.as_deref() != Some(k.as_str())
    }) {
        return true;
    }
    let live_prompt = mounted_prompt_session(desk, mounted);
    desk.features
        .opencode
        .compose
        .has_unmounted_draft_input(live_prompt.as_deref())
}

/// Clear focus and preedit on any OpenCode text field whose widget is no
/// longer mounted, preserving committed draft text.
pub(in crate::features::opencode) fn retire_unmounted(
    desk: &mut Desk,
    mounted: &HashSet<String>,
) -> bool {
    let live_question = mounted_question_key(desk, mounted);
    let mut retired = stale_search(desk, mounted);
    if retired {
        blur_search(desk);
    }
    for (k, edit) in &mut desk.dock_mut().typed {
        if (edit.focused || edit.is_composing()) && live_question.as_deref() != Some(k.as_str()) {
            edit.focused = false;
            edit.cancel_composition();
            retired = true;
        }
    }
    let live_prompt = mounted_prompt_session(desk, mounted);
    retired |= desk
        .features
        .opencode
        .compose
        .retire_draft_inputs(live_prompt.as_deref());
    retired
}
