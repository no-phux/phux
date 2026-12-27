use super::super::{Density, Form, Inputs, MotionStyle, PhoneStyle, Rgb8, forced};

/// Each input turned on its own, from `base`. The pattern names every
/// field with no `..`, so a knob added to `Inputs` does not build until it
/// is turned here too.
pub(super) fn each_turned(base: Inputs) -> Vec<(&'static str, Inputs)> {
    let Inputs {
        form,
        square_corners: _,
        phone_style: _,
        theme,
        dark,
        forced,
        glass,
        type_scale,
        increased_contrast: _,
        reduce_transparency: _,
        reduce_motion: _,
        bold_text: _,
        motion: _,
        active: _,
        density,
        accent,
    } = base;
    let contrast = forced::Forced::from(crate::test_support::visual::forced_colors(true));
    let nord = crate::theme::find("nord").copied();
    let other = match density {
        Density::Comfortable => Density::Compact,
        Density::Compact => Density::Comfortable,
    };
    vec![
        (
            "form",
            Inputs {
                form: match form {
                    Form::Desktop => Form::Phone,
                    Form::Phone => Form::Desktop,
                },
                ..base
            },
        ),
        (
            "theme",
            Inputs {
                theme: if theme.is_some() { None } else { nord },
                ..base
            },
        ),
        (
            "dark",
            Inputs {
                dark: !dark,
                ..base
            },
        ),
        (
            "forced",
            Inputs {
                forced: forced.xor(Some(contrast)),
                ..base
            },
        ),
        (
            "glass",
            Inputs {
                glass: glass + 0.5,
                ..base
            },
        ),
        (
            "type_scale",
            Inputs {
                type_scale: type_scale * 1.25,
                ..base
            },
        ),
    ]
    .into_iter()
    .chain(accessibility_turned(base))
    .chain(chrome_turned(base, other, accent))
    .collect()
}

/// The accessibility inputs turned on their own, from `base`.
fn accessibility_turned(base: Inputs) -> Vec<(&'static str, Inputs)> {
    let Inputs {
        increased_contrast,
        reduce_transparency,
        reduce_motion,
        bold_text,
        motion,
        active,
        ..
    } = base;
    vec![
        (
            "increased_contrast",
            Inputs {
                increased_contrast: !increased_contrast,
                ..base
            },
        ),
        (
            "reduce_transparency",
            Inputs {
                reduce_transparency: !reduce_transparency,
                ..base
            },
        ),
        (
            "reduce_motion",
            Inputs {
                reduce_motion: !reduce_motion,
                ..base
            },
        ),
        (
            "bold_text",
            Inputs {
                bold_text: !bold_text,
                ..base
            },
        ),
        (
            "motion",
            Inputs {
                motion: match motion {
                    MotionStyle::Natural => MotionStyle::Snappy,
                    MotionStyle::Snappy | MotionStyle::Off => MotionStyle::Natural,
                },
                ..base
            },
        ),
        (
            "active",
            Inputs {
                active: !active,
                ..base
            },
        ),
    ]
}

/// The chrome's density and accent turned on their own, from `base`.
fn chrome_turned(
    base: Inputs,
    other: Density,
    accent: Option<Rgb8>,
) -> Vec<(&'static str, Inputs)> {
    vec![
        (
            "square_corners",
            Inputs {
                square_corners: !base.square_corners,
                ..base
            },
        ),
        (
            "phone_style",
            Inputs {
                phone_style: match base.phone_style {
                    PhoneStyle::Classic => PhoneStyle::Angular,
                    PhoneStyle::Angular => PhoneStyle::Classic,
                },
                ..base
            },
        ),
        (
            "density",
            Inputs {
                density: other,
                ..base
            },
        ),
        (
            "accent",
            Inputs {
                accent: accent.xor(Some(Rgb8 {
                    r: 255,
                    g: 45,
                    b: 85,
                })),
                ..base
            },
        ),
    ]
}
