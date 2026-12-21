//! Primary host-touch admission, retirement and textbox ownership.
use super::{Desk, Runtime, TouchPhase};

pub(super) fn admit(rt: &mut Runtime<Desk>, id: u64, phase: TouchPhase) -> bool {
    let touching = rt.touching();
    let Some(phone) = rt.state.phone.as_mut() else {
        return true;
    };
    let primary = &mut phone.dismiss.primary;
    if phase == TouchPhase::Started {
        if primary.is_some() || touching {
            return false;
        }
        *primary = Some(id);
    }
    if *primary != Some(id) {
        return false;
    }
    if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
        *primary = None;
    }
    true
}

pub(crate) fn flush_cancelled(rt: &mut Runtime<Desk>, time: f64) {
    let id = rt
        .state
        .phone
        .as_mut()
        .and_then(|p| p.dismiss.cancelled.take());
    if let Some(id) = id {
        release_notice(rt);
        rt.touch(id, TouchPhase::Cancelled, 0.0, 0.0, time);
    }
}

/// Rune no longer synthesizes mouse hover for touches. Observe the admitted
/// contact over the reading surface, but leave its tap and pan with Rune.
pub(super) fn observe_notice(rt: &mut Runtime<Desk>, phase: TouchPhase, x: f32, y: f32) {
    match phase {
        TouchPhase::Started if on_notice_words(rt, x, y) => rt.update(Desk::press_toast),
        TouchPhase::Ended | TouchPhase::Cancelled => release_notice(rt),
        _ => {}
    }
}

fn on_notice_words(rt: &Runtime<Desk>, x: f32, y: f32) -> bool {
    const WORDS: &str = "toast-words";
    if rt.state.toasts().is_empty()
        || !rt.contains_with(WORDS, x, y, rune::Pick::new().interactive(true))
    {
        return false;
    }
    rt.element_at(x, y)
        .is_some_and(|top| rt.element_at_in(WORDS, x, y).as_ref() == Some(&top))
}

fn release_notice(rt: &mut Runtime<Desk>) {
    if matches!(
        rt.state.toasts().state(),
        rune_kit::toast_stack::ToastStackState::Held { .. }
    ) {
        rt.update(Desk::release_toast);
    }
}

/// Text editing owns the actual hit subtree, including dynamic question
/// fields and textbox shells. This runs once on landing, never per move.
pub(super) fn on_textbox(rt: &Runtime<Desk>, x: f32, y: f32) -> bool {
    let Some(picked) = rt.element_at(x, y) else {
        return false;
    };
    rt.elements()
        .into_iter()
        .filter(crate::desk::native_input::editor_candidate)
        .any(|e| {
            let Some(rest) = picked.path().strip_prefix(&e.path) else {
                return false;
            };
            rest.is_empty() || rest.starts_with('/')
        })
}
