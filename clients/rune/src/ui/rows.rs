//! phux's own row pieces (OWN): the selected lift, its increased-contrast
//! cue and the disclosure chevron, built only from tokens.

use rune::{El, el};

use super::tokens::{Paint, Tokens};

/// A flat fill distinguishes selection from hover. Increased contrast also
/// draws a leading mark, which remains visible when forced colours drop fills.
pub(crate) fn lifted(e: El, t: &Tokens) -> El {
    contrast_cue(e.fill(t.roles.wash.selected.paint()), t)
}

/// Under increased contrast, selection's ≥ 3:1 cue: a leading accent bar.
pub(in crate::ui) fn contrast_cue(e: El, t: &Tokens) -> El {
    let r = &t.roles;
    if !t.increased_contrast {
        return e;
    }
    e.child(
        el().pin(Some(0.0), Some(t.space.s1), None, Some(t.space.s1))
            .w(t.space.s0_5)
            .radius(t.radius.full)
            .fill(r.accent.accent.paint())
            .inert()
            .a11y_hidden(),
    )
}

/// A disclosure: pointing on while what it heads is folded or lies
/// elsewhere, down while open. One glyph and one ink, the tertiary ink a
/// system list gives its chevrons, on every surface; each form sizes it
/// to its own grid.
pub(in crate::ui) fn disclosure(folded: bool, size: f32, t: &Tokens) -> El {
    let icon = if folded {
        &super::icons::CHEVRON_RIGHT
    } else {
        &super::icons::CHEVRON
    };
    rune::icon(icon, size)
        .color(t.roles.text.faint.paint())
        .a11y_hidden()
}
