use phux_design::{Mode, Rgb8, Roles};

use super::Inputs;
use crate::theme::Theme;

/// The theme whose colours read on this surface.
pub(super) fn palette(inputs: &Inputs) -> Option<Theme> {
    // A program may reverse the terminal ground. Use matching house colours.
    inputs.theme.filter(|t| t.dark == inputs.dark)
}

/// The solver's input for a Rune theme.
pub(crate) fn theme_input(t: &Theme) -> phux_design::Theme {
    phux_design::Theme {
        bg: Rgb8::hex(t.background),
        fg: Rgb8::hex(t.foreground),
        ansi: t.ansi.map(Rgb8::hex),
        cursor: Some(Rgb8::hex(t.cursor)),
        accent: Some(Rgb8::hex(t.accent)),
        selection_bg: t.selection.map(Rgb8::hex),
        dark: Some(t.dark),
    }
}

/// The roles a window draws with: the authored house look with no theme
/// (or the house terminal picked as a theme), else the theme derived.
/// Under increased contrast, the same solved for its higher floors.
pub(super) fn roles_for(inputs: &Inputs) -> Roles {
    let mut roles = solved(inputs);
    inputs.apply_phone_inks(&mut roles);

    // A grey accent quieter than dim text would invert every emphasis it
    // inks: a palette match, an accent icon or link would be the dimmest
    // thing on screen (Omarchy's Vantablack). Emphasis takes body text
    // there, as the TUI's focus does; weight still marks a match.
    roles.accent.accent_text = roles.emphasis();
    inputs.forced.map_or(roles, |f| f.roles(&roles))
}

pub(super) fn solved(inputs: &Inputs) -> Roles {
    let palette = palette(inputs);
    let dark = palette.map_or(inputs.dark, |t| t.dark);
    let mode = if dark { Mode::Dark } else { Mode::Light };
    let params = phux_design::Params::house();
    let theme = palette.filter(|t| !matches!(t.id, "phux" | "phux-light"));
    match (theme, inputs.increased_contrast) {
        (None, false) => Roles::house(mode),
        (None, true) => Roles::house_contrast_more(mode),
        (Some(t), rest) => {
            let input = theme_input(&t);
            let derived = phux_design::derive(&input, &params);
            if rest {
                phux_design::contrast_more(&derived, &input.ansi, &params)
            } else {
                derived
            }
        }
    }
}
