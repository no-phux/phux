//! phux's own rows (OWN): the one list row every list draws, and the one
//! selection policy (fill, weight, ring) a row, tab or chip takes. A
//! selected look is reached only through here, so the fill, the weight
//! and the increased-contrast cue move together.

use rune::{Color, El, TextStyle, el};

use super::tokens::{Paint, Tokens, Voice};

#[cfg(test)]
pub(crate) mod forced;
mod list_row;

pub(crate) use list_row::{ListRow, Rhythm};

/// A flat fill distinguishes selection from hover. Increased contrast also
/// draws a leading mark, which remains visible when forced colours drop fills.
pub(crate) fn lifted(e: El, t: &Tokens) -> El {
    contrast_cue(e.fill(t.roles.wash.selected.paint()), t)
}

/// What a selected label weighs: one step up from its role, so selection
/// reads without the text changing size or width much.
pub(crate) fn selected_font(base: TextStyle) -> TextStyle {
    base.medium()
}

/// A label's type, selected or not, in the one policy.
pub(crate) fn label_font(base: TextStyle, selected: bool) -> TextStyle {
    if selected { selected_font(base) } else { base }
}

/// The keyboard ring a row or tab draws: inside its edge, where a scroll
/// viewport cannot clip it and a selection rail cannot merge with it.
pub(crate) fn inset_ring(e: El, t: &Tokens) -> El {
    let width = t.space.focus_ring.width;
    e.focus_ring(width, -width, t.roles.border.focus.paint())
}

/// The face of a key that is on (the phone's keyboard toggle, the
/// composer's): a toggle, not a selection, so it takes no selection cue.
pub(crate) fn toggled(t: &Tokens) -> Color {
    t.roles.wash.selected.paint()
}

/// A key cap's face on the drawn keyboard: a raised key, not a selection.
pub(crate) fn key_face(t: &Tokens) -> Color {
    t.roles.wash.selected.paint()
}

/// The fill behind selected text in an editor.
pub(crate) fn text_selection(t: &Tokens) -> Color {
    t.roles.wash.selected.paint()
}

/// Where a drag would land: a hairline in the focus ring's colour while
/// `on`. A border takes no room, so nothing moves as it lights.
pub(crate) fn drop_outline(e: El, on: bool, t: &Tokens) -> El {
    if !on {
        return e;
    }
    e.border(t.space.hairline, t.roles.border.focus.paint())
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
/// elsewhere, turned a quarter down while open, on the select spring. One
/// glyph and one ink, the tertiary ink a system list gives its chevrons,
/// on every surface; each form sizes it to its own grid.
pub(in crate::ui) fn disclosure(folded: bool, size: f32, t: &Tokens) -> El {
    let turn = if folded {
        0.0
    } else {
        std::f32::consts::FRAC_PI_2
    };
    rune::icon(&super::icons::CHEVRON_RIGHT, size)
        .key("disclosure")
        .color(t.roles.text.faint.paint())
        .rotate(turn)
        .rotate_motion(t.motion.select.enter)
        .a11y_hidden()
}

/// The selection's fill as a pill under a row's contents, matched by `id`
/// so it slides from the row selected before to this one on the select
/// spring, behind their words, rather than one row's fill fading as
/// another's lights. Call it on the row before its contents, so the pill
/// paints under them.
pub(crate) fn sliding_selection(e: El, id: &str, radius: f32, t: &Tokens) -> El {
    let pill = el()
        .key(id.to_owned())
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .radius(radius)
        .fill(t.roles.wash.selected.paint())
        .matched(id.to_owned())
        .matched_in_place()
        .matched_motion(t.motion.select.enter)
        .transition(super::motion::fade_on(t.motion.select, t))
        .inert()
        .a11y_hidden();
    contrast_cue(e.child(pill), t)
}

#[cfg(test)]
mod tests {
    /// The selected fill is reached only through this module, so the
    /// fill and its increased-contrast cue cannot part.
    #[test]
    fn only_the_rows_module_reads_the_selected_wash() {
        let ui = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui");
        let mut stack = vec![ui.clone()];
        let mut readers = Vec::new();
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).expect("src/ui").flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                let owned = path.starts_with(ui.join("rows"))
                    || path.starts_with(ui.join("tokens"))
                    || path == ui.join("rows.rs");
                let source = std::fs::read_to_string(&path).unwrap_or_default();
                if !owned && source.contains("wash.selected") {
                    readers.push(path.display().to_string());
                }
            }
        }
        assert!(
            readers.is_empty(),
            "use rows::lifted or a named role: {readers:?}"
        );
    }
}
