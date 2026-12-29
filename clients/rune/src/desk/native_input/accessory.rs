//! Synchronous drawn keys for app-owned sheet fields in either phone host.
//! The system keyboard owns native field shift/control editing traits.
use super::super::questions::Owner;
use super::super::{Desk, input::Modal, phone::Soft};
use super::target::Field;
use rune::{ElementInfo, Key, KeyEvent, Runtime, Tx};
use std::collections::HashSet;

pub(crate) const IDLE_FIELD_FOCUS: &str = "phone-field-idle";

pub(super) fn feature_field_focused(d: &Desk) -> bool {
    crate::features::native_field_focused(d)
}

pub(super) fn blur_feature_field(d: &mut Desk, tx: &mut Tx) {
    crate::features::native_field_blur(d);
    d.phone.release();
    d.connection.preedit = None;
    if d.native.is_some() {
        tx.focus(IDLE_FIELD_FOCUS, false);
    } else {
        tx.blur();
    }
    tx.instant();
}

pub(crate) fn editing(d: &Desk) -> bool {
    d.modal().is_some()
        || d.active_composer().is_some()
        || question_focused(d)
        || super::feature_field_focused(d)
}

pub(crate) fn field_focused(d: &Desk) -> bool {
    match d.modal() {
        Some(Modal::Palette) => d.palette_query.focused,
        Some(Modal::FindField) => d.connection.find_query.focused,
        Some(Modal::Rename) => d.connection.tabs.rename_field.focused,
        Some(Modal::Machines) => d.machines.field.focused,
        Some(Modal::Settings) => d.settings_search_focused(),
        #[cfg(feature = "line2")]
        Some(Modal::Inbox) if d.server().is_some() => {
            d.server().is_some_and(|on| on.answers.written().is_some())
        }
        Some(Modal::Inbox) => d.inbox.reply.focused || question_focused(d),
        Some(Modal::FeatureField) => super::feature_field_focused(d) || shown_question_focused(d),
        None => d.composer_is_typed_in() || shown_question_focused(d),
        _ => false,
    }
}

fn question_focused(d: &Desk) -> bool {
    d.inbox
        .questions
        .drafts
        .values()
        .any(|draft| draft.texts.values().any(|edit| edit.focused))
}

/// Whether ACP question `owner` is legitimately mounted on the currently
/// shown pane: either directly on its parent terminal, or inside a feature's
/// ACP question panel bound to that exact parent terminal and exact agent.
fn question_on_shown(d: &Desk, owner: &Owner) -> bool {
    let Some(shown) = d.connection.shown.as_ref() else {
        return false;
    };
    if &shown.resource == owner.terminal() {
        return true;
    }
    crate::features::acp_question_host(d, &shown.resource).is_some_and(|(terminal, agent)| {
        &terminal == owner.terminal()
            && d.inbox
                .questions
                .views
                .get(&terminal)
                .is_some_and(|(session, _)| session == &agent)
    })
}

fn shown_question_focused(d: &Desk) -> bool {
    d.inbox.questions.drafts.iter().any(|(owner, draft)| {
        d.inbox.questions.enabled(owner).is_some()
            && question_on_shown(d, owner)
            && draft.texts.values().any(|edit| edit.focused)
    })
}

pub(crate) fn done(d: &mut Desk, tx: &mut Tx) {
    if d.active_composer().is_some() {
        d.phone.keyboard |= !d.composer_stands();
        d.close_composer(tx);
        return;
    }
    if d.modal() == Some(Modal::PhoneNavigation) {
        d.blur_phone_search(tx);
        return;
    }
    if d.settings_open {
        d.blur_settings_search(tx);
        return;
    }
    for edit in [
        &mut d.palette_query,
        &mut d.connection.find_query,
        &mut d.connection.tabs.rename_field,
        &mut d.inbox.reply,
        &mut d.machines.field,
    ] {
        edit.focused = false;
        edit.cancel_composition();
    }
    for draft in d.inbox.questions.drafts.values_mut() {
        for edit in draft.texts.values_mut() {
            edit.focused = false;
            edit.cancel_composition();
        }
    }
    #[cfg(feature = "line2")]
    if let Some(on) = d.phone.server_mut() {
        on.server.answers.blur();
    }
    crate::features::native_field_blur(d);
    // Unfocusing hides the field's keyboard. Whether the terminal shows one
    // is its own choice, and still stands when this sheet closes.
    d.phone.release();
    d.connection.preedit = None;
    // Keep focus inside the sheet when the accessory and its Done disappear;
    // blurring would let the sheet immediately refocus its first field.
    tx.focus(IDLE_FIELD_FOCUS, false);
    tx.instant();
}

pub(in crate::desk) fn soft(d: &mut Desk, soft: &Soft, tx: &mut Tx) -> bool {
    let field = match d.modal() {
        Some(Modal::Palette) => Field::Palette,
        Some(Modal::FindField) => Field::Find,
        Some(Modal::Rename) => Field::Rename,
        Some(Modal::Machines) => Field::Machine,
        Some(Modal::Inbox) => return inbox(d, soft, tx),
        Some(Modal::FeatureField) => {
            let connection = super::connection_key(d);
            if let Some(field) = crate::features::native_field_active(d, &connection) {
                send(d, &Field::Feature(field), soft, tx);
            } else if d.native.is_some() && question(d, soft, tx) {
                // ACP question editor shown inside the feature's dock.
            } else {
                d.phone.release();
            }
            return true;
        }
        Some(modal) => {
            modal_soft(d, modal, soft, tx);
            return true;
        }
        None if d.native.is_some() => {
            if let Some(owner) = d.active_composer().cloned() {
                Field::Composer(owner)
            } else if question(d, soft, tx) {
                return true;
            } else if d
                .shown_resource()
                .is_some_and(|id| crate::features::draws(d, id).is_some())
            {
                d.phone.release();
                return true;
            } else {
                return false;
            }
        }
        None if d
            .shown_resource()
            .is_some_and(|id| crate::features::draws(d, id).is_some()) =>
        {
            d.phone.release();
            return true;
        }
        None => return false,
    };
    send(d, &field, soft, tx);
    true
}

fn modal_soft(d: &mut Desk, modal: Modal, soft: &Soft, tx: &mut Tx) {
    if matches!(soft, Soft::Key(Key::Escape)) && d.dismiss_surface(modal) {
        return;
    }
    let handle: fn(&mut Desk, &KeyEvent, &mut Tx) = match modal {
        Modal::PhoneNavigation => Desk::phone_navigation_soft,
        Modal::Settings => Desk::settings_soft,
        Modal::PhonePicker => |d, event, _| {
            d.phone_picker_key(event);
        },
        Modal::Confirm => |d, event, _| {
            d.confirm_key(event);
        },
        _ => return,
    };
    let event = field_event(d, soft);
    handle(d, &event, tx);
}

fn field_event(d: &mut Desk, soft: &Soft) -> KeyEvent {
    crate::keys::plain(d.phone.for_field(soft.clone()))
}

fn inbox(d: &mut Desk, soft: &Soft, tx: &mut Tx) -> bool {
    let connection = super::connection_key(d);
    if d.inbox.reply.focused && Field::resolve(d, "inbox-reply", &connection).is_some() {
        send(d, &Field::Inbox, soft, tx);
        return true;
    }
    #[cfg(feature = "line2")]
    if let Some(writing) = (d.server()).and_then(|on| on.answers.focused(&on.computer)) {
        send(d, &Field::Answer(Box::new(writing)), soft, tx);
        return true;
    }
    // Only the native bridge retires unmounted ACP focus. A retained draft
    // flag alone must not enable a hidden ACP editor in the drawn preview.
    if d.native.is_some() && question(d, soft, tx) {
        return true;
    }
    // Navigation/close still works without a mounted reply editor. Other
    // keys are consumed, never inserted into a hidden draft or terminal.
    let event = field_event(d, soft);
    d.inbox_key(&event, tx);
    true
}

fn send(d: &mut Desk, field: &Field, soft: &Soft, tx: &mut Tx) {
    let event = field_event(d, soft);
    field.key(d, &event, tx);
}

fn question(d: &mut Desk, soft: &Soft, tx: &mut Tx) -> bool {
    let focused: Vec<_> = d
        .inbox
        .questions
        .drafts
        .iter()
        .flat_map(|(question, draft)| {
            draft
                .texts
                .iter()
                .filter(|(_, edit)| edit.focused)
                .map(move |(field, _)| question.field_key(field))
        })
        .collect();
    let [key] = focused.as_slice() else {
        return !focused.is_empty();
    };
    // A held/retired/ambiguous request consumes the key without sending it.
    if let Some((field, _)) = Field::question(d, key) {
        if let Field::Question { owner, .. } = &field
            && matches!(d.modal(), None | Some(Modal::FeatureField))
            && !question_on_shown(d, owner)
        {
            d.phone.release();
            return true;
        }
        send(d, &field, soft, tx);
    }
    true
}

fn textboxes<'a>(elements: impl Iterator<Item = &'a ElementInfo>) -> HashSet<String> {
    elements
        .filter(|e| super::editor_candidate(e) && !e.exiting)
        .filter_map(|e| e.key.clone())
        .collect()
}

/// Held fields stay mounted for retirement but cannot receive focus.
pub(super) fn reconcile_fields(rt: &mut Runtime<Desk>, elements: &mut Vec<ElementInfo>) -> bool {
    let retired = retire_unmounted(rt, elements);
    let active = elements.iter().filter(|e| !e.inert && !e.exiting);
    let Some(focused) = active
        .clone()
        .find(|e| e.focused)
        .and_then(|e| e.key.as_deref())
    else {
        return retired;
    };
    let Some(target) =
        crate::features::native_field_focus_target(&rt.state, &textboxes(active), Some(focused))
    else {
        return retired;
    };
    rt.update(|_, tx| {
        tx.focus(target, false);
        tx.instant();
    });
    *elements = rt.elements();
    true
}

/// Retained ACP drafts survive navigation, but their focus must not. Rune
/// does not clear the model's flag when its bound field is unmounted. Keep
/// mounted held fields fail-closed; retire only fields absent from the view.
fn retire_unmounted(rt: &mut Runtime<Desk>, elements: &mut Vec<ElementInfo>) -> bool {
    if rt.state.native.is_none() {
        return false;
    }
    let mounted = textboxes(elements.iter());
    #[cfg(feature = "line2")]
    if (rt.state.server()).is_some_and(|on| on.answers.is_left(&mounted)) {
        rt.update(|d, _| {
            if let Some(on) = d.phone.server_mut() {
                on.server.answers.blur();
            }
        });
    }
    let hidden = unmounted_fields(&rt.state, &mounted);
    let feature_needs = crate::features::native_field_needs_retire_unmounted(&rt.state, &mounted);
    if hidden.is_empty() && !feature_needs {
        return false;
    }
    let mut retired = !hidden.is_empty();
    rt.update(|d, tx| {
        for (question, field) in hidden {
            if let Some(edit) = d
                .inbox
                .questions
                .drafts
                .get_mut(&question)
                .and_then(|draft| draft.texts.get_mut(&field))
            {
                edit.focused = false;
                edit.cancel_composition();
            }
        }
        retired |= crate::features::native_field_retire_unmounted(d, &mounted);
        if retired {
            tx.instant();
        }
    });
    // Never carry pre-update focus across a runtime mutation.
    *elements = rt.elements();
    retired
}

fn unmounted_fields(d: &Desk, mounted: &HashSet<String>) -> Vec<(Owner, String)> {
    let mut hidden = Vec::new();
    for (question, draft) in &d.inbox.questions.drafts {
        for (field, edit) in &draft.texts {
            if (edit.focused || edit.is_composing())
                && !mounted.contains(&question.field_key(field))
            {
                hidden.push((question.clone(), field.clone()));
            }
        }
    }
    hidden
}

pub(super) const fn held(d: &Desk) -> bool {
    d.phone.ctrl || d.phone.alt || d.phone.shift || d.phone.capital
}

pub(super) fn text(d: &mut Desk, text: String, tx: &mut Tx) {
    d.connection.preedit = None;
    if d.document_text(&text) {
        d.phone.release();
        return;
    }
    if held(d) && text.chars().count() == 1 {
        if let Some(c) = text.chars().next() {
            d.soft(&Soft::Char(c), tx);
        }
    } else {
        // An IME/dictation phrase is committed Unicode, not a sequence of
        // physical modifier chords. Consume one-shot latches without splitting
        // its graphemes or leaving a stale Control waiting for the next key.
        d.phone.release();
        d.ime(&rune::Ime::Commit(text));
    }
}

pub(super) fn key(d: &mut Desk, event: &KeyEvent, tx: &mut Tx) {
    if !held(d) || event.mods.cmd {
        d.key(event, tx);
        return;
    }
    let phone = &mut d.phone;
    phone.ctrl |= event.mods.ctrl;
    phone.alt |= event.mods.alt;
    phone.shift |= event.mods.shift;
    d.soft(&Soft::Key(event.key.clone()), tx);
}
