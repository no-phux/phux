//! A key press as one more chord of the person's own keymap.

use phux_config::keybind::{Feed, KeyChord, ResolvedAction, Resolver};
use phux_protocol::input::key::{KeyAction, KeyEvent, ModSet};

use super::args::str_arg;

/// Result of feeding a key event through the resolver.
pub(in crate::attach) enum ChordOutcome {
    /// Chord extended a partial sequence; absorb and wait.
    Partial,
    /// Chord completed a binding; effects follow.
    Resolved(ResolvedAction),
    /// An exclusive key mode ate a key it does not bind.
    Swallowed,
}

/// Feed a key press to the resolver (releases and repeats are ignored, so
/// held keys do not re-fire). `None` on no match.
pub(in crate::attach) fn consume_chord(
    resolver: &mut Resolver,
    key_event: &KeyEvent,
) -> Option<ChordOutcome> {
    if !matches!(key_event.action, KeyAction::Press) {
        return None;
    }
    let chord = KeyChord {
        // A kitty-mode host reports Caps/Num Lock on `CSI u` keys (Ctrl+A is
        // `CSI 97;69u` with Caps Lock on); bindings name held modifiers only.
        modifiers: key_event.mods - (ModSet::CAPS_LOCK | ModSet::NUM_LOCK),
        key: key_event.key,
    };
    match resolver.feed(chord) {
        Feed::NoMatch => None,
        Feed::Partial => {
            // Mid-chord: the user is partway through a multi-chord binding.
            // Debug (not info) — chord progress is finer-grained than the
            // resolved-action lifecycle event in `run_action`.
            tracing::debug!("chord: partial match, awaiting next chord");
            Some(ChordOutcome::Partial)
        }
        Feed::Resolved(r) => {
            tracing::debug!(action = %r.action, "chord: resolved to action");
            Some(ChordOutcome::Resolved(r))
        }
        Feed::Swallowed => {
            tracing::debug!("chord: swallowed by an exclusive key mode");
            Some(ChordOutcome::Swallowed)
        }
    }
}

/// `enter-mode { name, once? }`: whether there is such a key mode, which is
/// the active one then.
pub(in crate::attach) fn enters_mode(resolver: &mut Resolver, action: &ResolvedAction) -> bool {
    let once = action
        .args
        .get("once")
        .and_then(toml::Value::as_bool)
        .unwrap_or(false);
    str_arg(action, "name").is_some_and(|name| resolver.enter_mode(&name, once))
}
