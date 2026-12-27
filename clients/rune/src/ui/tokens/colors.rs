use phux_design::{Mode, Rgb8, Roles};
use rune::Color;

use super::{Form, Inputs, phone};
use crate::num;
use crate::theme::Theme;

/// The theme whose colours read on this surface.
fn palette(inputs: &Inputs) -> Option<Theme> {
    // A program may reverse the terminal ground. Use matching house colours.
    inputs
        .theme
        .filter(|t| inputs.form != Form::Phone || t.dark == inputs.dark)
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
    if inputs.form == Form::Phone
        && !inputs.increased_contrast
        && inputs.forced.is_none()
        && let Some(theme) = palette(inputs).and_then(|t| phux_design::catalog().find(t.id))
    {
        phone::apply_inks(theme, &mut roles);
    }
    if let Some(accent) = inputs.accent {
        follow_accent(&mut roles, accent);
    }
    // A grey accent quieter than dim text would invert every emphasis it
    // inks: a palette match, an accent icon or link would be the dimmest
    // thing on screen (Omarchy's Vantablack). Emphasis takes body text
    // there, as the TUI's focus does; weight still marks a match.
    roles.accent.accent_text = roles.emphasis();
    inputs.forced.map_or(roles, |f| f.roles(&roles))
}

/// The system's accent in place of the look's: fills, their ink and the
/// focus ring, as macOS draws its own controls. Text keeps the look's
/// emphasis, which `roles_for` sets after.
fn follow_accent(roles: &mut Roles, accent: Rgb8) {
    let lut = phux_design::Params::house().srgb_lut;
    let fill = accent.opaque();
    roles.accent.accent = fill;
    roles.accent.hi = fill;
    roles.accent.lo = fill;
    roles.accent.on_accent = phux_design::solve::on_fill(accent, lut).opaque();
    roles.border.focus = fill;
}

/// A Rune colour (linear light) as the sRGB bytes the solver reads.
pub(crate) fn srgb8(c: Color) -> Rgb8 {
    let channel = |v: f32| {
        let v = v.clamp(0.0, 1.0);
        let s = if v <= 0.003_130_8 {
            v * 12.92
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        };
        num::sat_u8((s * 255.0).round())
    };
    Rgb8 {
        r: channel(c.r),
        g: channel(c.g),
        b: channel(c.b),
    }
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
