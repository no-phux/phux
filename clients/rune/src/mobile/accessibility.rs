//! `VoiceOver`, Switch Control and Voice Control over Rune's own drawing.
//!
//! The native host reads the tree (`Runtime::accessibility_json`) and
//! builds a `UIAccessibilityElement` for each node a reader stops on
//! (`ios/Sources/RuneAccessibility.swift`). What a reader asks of one comes
//! back here by its key and a verb, and runs at the next frame through the
//! same handlers a finger reaches. Two verbs name no element: `VoiceOver`'s
//! two-finger scrub (`escape`) and its three-finger swipe sideways
//! (`page-forward`, `page-back`), the gestures it takes from the screen.

use rune::accesskit::{Action, ActionData};

use super::State;

/// Ask what `verb` names of the element keyed `key`, or of the view for a
/// verb that names none. True when it was queued or done; false when
/// nothing so keyed supports it, so the host can fall back to a touch.
pub fn accessibility_action(rt: &mut rune::Runtime<State>, key: &str, verb: &str) -> bool {
    match verb {
        "escape" => escape(rt),
        "page-forward" => page(rt, 1),
        "page-back" => page(rt, -1),
        _ => parse(verb).is_some_and(|(action, data)| rt.accessibility_action(key, action, data)),
    }
}

/// A verb as the accessibility action it names: the tree's own action
/// names (`actions` in `accessibility_json`), or `custom:<id>` for one of a
/// node's `customActions`.
fn parse(verb: &str) -> Option<(Action, Option<ActionData>)> {
    if let Some(id) = verb.strip_prefix("custom:") {
        let id = id.parse().ok()?;
        return Some((Action::CustomAction, Some(ActionData::CustomAction(id))));
    }
    let action = match verb {
        "click" => Action::Click,
        "focus" => Action::Focus,
        "increment" => Action::Increment,
        "decrement" => Action::Decrement,
        "expand" => Action::Expand,
        "collapse" => Action::Collapse,
        "context-menu" => Action::ShowContextMenu,
        "scroll-up" => Action::ScrollUp,
        "scroll-down" => Action::ScrollDown,
        "scroll-left" => Action::ScrollLeft,
        "scroll-right" => Action::ScrollRight,
        "scroll-into-view" => Action::ScrollIntoView,
        _ => return None,
    };
    Some((action, None))
}

/// The page on top goes, as its close control or a swipe takes it. A
/// typed reply or an edited name stays: discarding it is a decision.
fn escape(rt: &mut rune::Runtime<State>) -> bool {
    rt.update_if(|state, tx| {
        let Some(away) = state.swipe_away() else {
            return false;
        };
        state.swiped_away(away, tx);
        tx.animated();
        true
    })
}

/// The tab or session beside, as a sideways swipe pages them.
fn page(rt: &mut rune::Runtime<State>, step: isize) -> bool {
    rt.update_if(|state, tx| {
        let paged = state.page_beside(step > 0);
        if paged {
            tx.animated();
        }
        paged
    })
}

#[cfg(test)]
#[path = "accessibility_tests.rs"]
mod tests;
