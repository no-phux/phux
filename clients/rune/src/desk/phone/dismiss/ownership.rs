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
        rt.touch(id, TouchPhase::Cancelled, 0.0, 0.0, time);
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
        .filter(|e| e.role == "textbox")
        .any(|e| {
            let Some(rest) = picked.path().strip_prefix(&e.path) else {
                return false;
            };
            rest.is_empty() || rest.starts_with('/')
        })
}
