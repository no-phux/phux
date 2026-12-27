use std::rc::Rc;

use phux_design::{Mode, Roles};

use super::*;

fn system(dark: bool) -> Rc<Tokens> {
    crate::ui::tokens_for(dark, None)
}

/// Nesting, as the chrome's surfaces nest: a menu's items inside its
/// `md` panel by `s1` land on `sm`; anything inset past its outer radius
/// clamps to `xs`.
#[test]
fn nested_radii_run_parallel() {
    let t = system(true);
    let (r, s) = (&t.radius, &t.space);
    assert!((t.nested(r.md, s.s1) - r.sm).abs() < f32::EPSILON);
    assert!((t.nested(r.lg, s.sheet_pad) - r.xs).abs() < f32::EPSILON);
    for (outer, inset) in [(r.lg, s.s1), (r.lg, s.card_inset), (r.xl, s.s2)] {
        let inner = t.nested(outer, inset);
        assert!(inner <= outer - inset || (inner - r.xs).abs() < f32::EPSILON);
        assert!(inner >= r.xs);
    }
}

#[test]
fn increased_contrast_draws_the_solved_variant() {
    let t = Tokens::resolve(&Inputs {
        increased_contrast: true,
        ..Inputs::system(true)
    });
    assert_eq!(t.roles, Roles::house_contrast_more(Mode::Dark));
    assert!(!t.glass_allowed());
    assert_ne!(t.version, system(true).version);
}

#[test]
fn a_theme_derives_its_roles() {
    let nord = crate::theme::find("nord").unwrap();
    let t = Tokens::resolve(&Inputs {
        theme: Some(*nord),
        ..Inputs::system(false)
    });
    assert_eq!(t.roles.layer.ground, Rgb8::hex(0x2e_3440).opaque());
    assert!(t.dark(), "the theme's own mode beats the system's");
}

#[test]
fn matte_elevation_has_one_rim_and_no_inset_highlights() {
    for dark in [false, true] {
        let t = system(dark);
        for (tier, count) in [(Tier::Raised, 2), (Tier::Floating, 3), (Tier::Overlay, 3)] {
            let layers = t.tiers.of(tier);
            assert_eq!(layers.len(), count, "{tier:?}");
            let (ring, drops) = layers.split_first().unwrap();
            assert_eq!(ring.color, t.roles.border.base.paint());
            assert!(ring.blur == 0.0 && ring.spread > 0.0 && !ring.inset);
            assert!(drops.iter().all(|s| s.blur > 0.0 && !s.inset));
        }
    }
}

#[test]
fn type_roles_follow_the_text_scale() {
    let plain = system(true);
    let big = Tokens::resolve(&Inputs {
        type_scale: 1.5,
        ..Inputs::system(true)
    });
    assert!((big.ty.body.size - plain.ty.body.size * 1.5).abs() < 1e-4);
    assert!((big.kit.ty.ui.size - big.ty.body.size).abs() < 1e-4);
    assert_eq!(plain.ty.mono.family, MONO);
    assert_ne!(big.version, plain.version);
}

#[test]
fn a_theme_changing_under_one_id_changes_the_version() {
    // Omarchy swaps its palette under the id "omarchy": memos keyed on the
    // id went stale; keyed on the version they repaint.
    let base = *crate::theme::find("nord").unwrap();
    let swapped = crate::theme::Theme {
        background: 0x10_1010,
        ..base
    };
    let a = Tokens::resolve(&Inputs {
        theme: Some(base),
        ..Inputs::system(true)
    });
    let b = Tokens::resolve(&Inputs {
        theme: Some(swapped),
        ..Inputs::system(true)
    });
    assert_eq!(base.id, swapped.id);
    assert_ne!(a.version, b.version);
}

/// Each input turned on its own, from `base`. The pattern names every
/// field with no `..`, so a knob added to `Inputs` does not build until it
/// is turned here too.
fn each_turned(base: Inputs) -> Vec<(&'static str, Inputs)> {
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

/// Following the system accent recolours the fills and focus ring, with
/// ink that reads on the new fill, and nothing else.
#[test]
fn the_system_accent_takes_the_accent_roles() {
    let pink = Rgb8 {
        r: 255,
        g: 45,
        b: 85,
    };
    let own = Tokens::resolve(&Inputs::system(true));
    let followed = Tokens::resolve(&Inputs {
        accent: Some(pink),
        ..Inputs::system(true)
    });
    let r = &followed.roles;
    assert_eq!(r.accent.accent, pink.opaque());
    assert_eq!(r.border.focus, pink.opaque());
    assert_eq!(r.accent.on_accent.rgb(), Rgb8 { r: 0, g: 0, b: 0 });
    assert_eq!(r.layer, own.roles.layer, "grounds stay");
    assert_eq!(r.text, own.roles.text, "words stay");
}

#[test]
fn a_rune_colour_reads_back_as_its_bytes() {
    for hex in [0x00_7a_ff, 0x0a_84_ff, 0xff_2d_55, 0x00_00_00, 0xff_ff_ff] {
        let [_, r, g, b] = u32::to_be_bytes(hex);
        assert_eq!(super::srgb8(crate::theme::color(hex)), Rgb8 { r, g, b });
    }
}

/// Memos key on `version`, so a knob it missed would leave them painted in
/// the old look. It hashes the inputs whole: turning any one moves it.
#[test]
fn turning_any_input_changes_the_version() {
    let base = Inputs::system(true);
    let plain = Tokens::resolve(&base).version;
    for (name, turned) in each_turned(base) {
        assert_ne!(turned, base, "{name} turned");
        assert_ne!(
            Tokens::resolve(&turned).version,
            plain,
            "{name} moved the version"
        );
    }
}

#[test]
fn density_sets_the_list_rhythm() {
    let comfortable = system(true);
    let compact = Tokens::resolve(&Inputs {
        density: Density::Compact,
        ..Inputs::system(true)
    });
    assert_eq!(comfortable.list, List::at(Density::Comfortable));
    assert!((comfortable.list.row_h - comfortable.space.s8).abs() < f32::EPSILON);
    assert!(compact.list.row_h < comfortable.list.row_h);
    assert!(compact.list.gap < comfortable.list.gap);
}

/// Unset, the sidebar takes about a quarter of the window between its two
/// bounds; `[rune] sidebar-width` fixes it, within its own.
#[test]
fn the_sidebar_follows_the_window_unless_set() {
    use super::layout::sidebar_width;
    assert_eq!(sidebar_width(0.0, None), tok::SPACE.sidebar_w);
    assert_eq!(sidebar_width(500.0, None), 208.0);
    assert_eq!(sidebar_width(1000.0, None), 240.0);
    assert_eq!(sidebar_width(2000.0, None), 264.0);
    assert_eq!(sidebar_width(2000.0, Some(320.0)), 320.0);
    assert_eq!(sidebar_width(0.0, Some(20.0)), 160.0);
}

#[test]
fn every_state_has_a_mark_and_the_quiet_pair_differ_by_word() {
    let t = system(true);
    let seen = t.status.state(phux_design::State::DoneSeen);
    let idle = t.status.state(phux_design::State::Idle);
    assert!(std::ptr::eq(seen.icon, idle.icon));
    assert_ne!(seen.word, idle.word);
    let ended = t.status.state(phux_design::State::Ended);
    assert_eq!(ended.tone.ink, t.roles.text.faint.paint());
}

#[test]
fn forced_colors_draw_every_role_in_the_system_colours() {
    let sc = rune::SystemContrast {
        window: rune::Color::BLACK,
        text: rune::Color::WHITE,
        highlight: crate::theme::color(0x1a_ebff),
        highlight_text: rune::Color::BLACK,
        disabled: crate::theme::color(0x3f_f23f),
        button: rune::Color::BLACK,
        button_text: rune::Color::WHITE,
        link: crate::theme::color(0xff_ff00),
    };
    let t = Tokens::resolve(&Inputs {
        forced: Some(forced::Forced::from(sc)),
        ..Inputs::system(true)
    });
    let r = &t.roles;
    assert_eq!(r.layer.raised.to_hex(), "#000000");
    assert_eq!(r.text.text.to_hex(), "#FFFFFF");
    assert_eq!(
        r.status.needs_you, r.text.text,
        "status keeps mark and word, in text"
    );
    assert_eq!(r.wash.hover.a, 0, "washes drop");
    assert_eq!(r.accent.accent.to_hex(), "#1AEBFF");
    assert!(t.tiers.of(Tier::Overlay).is_empty(), "shadows drop");
    assert!(!t.glass_allowed());
}

#[test]
fn glass_stops_at_the_verified_floor() {
    let t = Tokens::resolve(&Inputs {
        glass: 1.0,
        ..Inputs::system(true)
    });
    let floor = phux_design::tokens::MATERIAL.glass.tint_min.dark;
    assert!((t.glass_tint_alpha(1.0) - floor).abs() < 1e-6);
    assert!((t.glass_tint_alpha(0.0) - 1.0).abs() < 1e-6);
    let calm = Tokens::resolve(&Inputs {
        reduce_transparency: true,
        ..Inputs::system(true)
    });
    assert!(
        (calm.glass_tint_alpha(1.0) - 1.0).abs() < 1e-6,
        "reduce transparency is opaque"
    );
}

/// Every colour in `roles` as Rune paints it, read from the generated
/// groups' `Debug` form so a role a brand release adds is included.
fn role_colors(roles: &Roles) -> Vec<rune::Color> {
    let text = format!("{roles:?}");
    let mut out = Vec::new();
    for chunk in text.split("Rgba {").skip(1) {
        let field = |name: &str| -> u8 {
            let at = chunk.find(&format!("{name}: ")).unwrap() + name.len() + 2;
            let end = chunk[at..].find([',', ' ', '}']).unwrap();
            chunk[at..at + end].parse().unwrap()
        };
        let c = phux_design::Rgb8 {
            r: field("r"),
            g: field("g"),
            b: field("b"),
        };
        out.push(c.with_alpha_byte(field("a")).paint());
    }
    out
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "a runtime view takes its state by reference"
)]
fn kit_parts(_: &(), cx: &mut rune::Cx<()>) -> rune::El {
    let t = Tokens::resolve(&Inputs::system(cx.system_dark()));
    let k = &t.kit;
    let mut layer = Vec::new();
    let menu = rune_kit::Menu::new("kit-menu")
        .standard()
        .open(true)
        .trigger(rune::text("Menu"))
        .item(rune_kit::MenuItem::new("Close"))
        .item(rune_kit::MenuItem::new("End session"))
        .build(k, &mut layer);
    let base = rune::col()
        .w_full()
        .h_full()
        .fill(t.roles.layer.ground.paint())
        .child(menu)
        .child(rune_kit::Progress::new(Some(0.4)).build(k))
        .child(
            rune_kit::shell::SidebarRow::new("phux")
                .subtitle("~/workspace")
                .build(k),
        )
        .child(
            rune_kit::shell::SidebarRow::new("site")
                .selected(true)
                .build(k),
        );
    rune_kit::root(base, layer)
}

#[test]
fn kit_components_paint_only_token_colours() {
    for dark in [true, false] {
        let t = system(dark);
        let mut allowed = role_colors(&t.roles);
        let c = &t.kit.c;
        // Kit-only mixes the tokens define: submit hover, the
        // contrast washes, the knob and its sheen, white and black.
        allowed.extend([
            c.submit_hover,
            c.contrast_hover,
            c.contrast_pressed,
            c.depth_top,
            c.depth_bottom,
            c.knob,
            rune::Color::WHITE,
            rune::Color::BLACK,
        ]);
        let close = |a: rune::Color, b: rune::Color| {
            (a.r - b.r).abs() < 2e-3
                && (a.g - b.g).abs() < 2e-3
                && (a.b - b.b).abs() < 2e-3
                && (a.a - b.a).abs() < 2e-3
        };
        let known = |x: rune::Color| x.a == 0.0 || allowed.iter().any(|a| close(*a, x));
        let mut rt =
            crate::test_support::runtime((), kit_parts, (800.0, 600.0), rune::Env::new(dark, 1.0));
        for at in [0.0, 1.0, 2.0] {
            rt.frame(at);
        }
        let elements = rt.elements();
        assert!(
            elements
                .iter()
                .any(|e| e.text.as_deref() == Some("End session")),
            "the menu opened"
        );
        let painted = elements.iter().filter(|e| e.fill.a > 0.0).count();
        assert!(painted >= 4, "the parts paint fills: {painted}");
        for e in &elements {
            assert!(
                known(e.fill),
                "dark {dark}: {} fills {}",
                e.path,
                e.fill.hex()
            );
            if let Some(ink) = e.text_color {
                assert!(known(ink), "dark {dark}: {} inks {}", e.path, ink.hex());
            }
        }
    }
}

/// Omarchy's Vantablack: every colour a grey, so `failed` is too.
const VANTABLACK: crate::theme::Theme = crate::theme::Theme {
    id: "vantablack",
    name: "Vantablack",
    dark: true,
    ansi: [
        0x00_0000, 0xa4_a4a4, 0xb6_b6b6, 0xce_cece, 0x8d_8d8d, 0x9b_9b9b, 0xb0_b0b0, 0xff_ffff,
        0x7a_7a7a, 0xa4_a4a4, 0xb6_b6b6, 0xce_cece, 0x8d_8d8d, 0x9b_9b9b, 0xb0_b0b0, 0xff_ffff,
    ],
    foreground: 0xff_ffff,
    background: 0x00_0000,
    cursor: 0xff_ffff,
    accent: 0x8d_8d8d,
    selection: Some(0x1a_1a1a),
    bold: None,
    selection_fg: None,
    cursor_text: None,
};

/// A grey `failed` cannot say danger, only look disabled, so a button that
/// ends something takes body text there; a hued one keeps the danger ink.
#[test]
fn a_grey_failed_tone_never_greys_out_the_verb() {
    use rune_kit::ButtonVariant;
    let grey = Tokens::resolve(&Inputs {
        theme: Some(VANTABLACK),
        ..Inputs::system(true)
    });
    assert!(grey.roles.recedes(grey.roles.status.failed));
    assert_eq!(grey.danger_button(), ButtonVariant::Neutral);
    for dark in [true, false] {
        assert_eq!(system(dark).danger_button(), ButtonVariant::Danger);
    }
}

/// A focused pane's rim opens at `border.control`: on a black ground its
/// lift casts no visible shadow, so the rim alone must say which pane has
/// the keys. That edge clears 3:1 on the ground in both house looks and in
/// a black theme; a resting rim's `border.base` does not.
#[test]
fn a_focused_pane_rim_reads_without_its_shadow() {
    let lut = phux_design::Params::house().srgb_lut;
    let black = Tokens::resolve(&Inputs {
        theme: Some(VANTABLACK),
        ..Inputs::system(true)
    });
    for t in [system(true), system(false), black] {
        let ground = t.roles.layer.ground.rgb();
        let b = &t.roles.border;
        let contrast = |c: phux_design::Rgb8| phux_design::solve::contrast(c, ground, lut);
        assert!(contrast(b.control.rgb()) >= 3.0);
        assert!(contrast(phux_design::solve::over(b.base, ground)) < 3.0);
    }
}

/// A grey accent quieter than dim text would make every emphasis (a
/// palette match, an accent icon) the dimmest ink on screen, so it takes
/// body text; a hued accent keeps its ink.
#[test]
fn a_grey_accent_never_dims_what_it_emphasises() {
    let black = Tokens::resolve(&Inputs {
        theme: Some(VANTABLACK),
        ..Inputs::system(true)
    });
    assert_eq!(black.roles.accent.accent_text, black.roles.text.text);
    for dark in [true, false] {
        let house = system(dark);
        assert_eq!(
            house.roles.accent.accent_text,
            Roles::house(if dark { Mode::Dark } else { Mode::Light })
                .accent
                .accent_text
        );
    }
}

const TIERS: [Tier; 3] = [Tier::Raised, Tier::Floating, Tier::Overlay];

fn presented(element: rune::El) -> Vec<rune::Shadow> {
    let mut rt = crate::test_support::runtime(
        element.key("shadow-probe").size(80.0, 40.0),
        |element, _| element.clone(),
        (120.0, 80.0),
        rune::Env::new(true, 2.0),
    );
    rt.set_system_reduced_motion(true);
    rt.frame(0.0);
    rt.presented_pose("shadow-probe")
        .unwrap()
        .shadows()
        .to_vec()
}

#[test]
fn own_and_kit_present_css_stacks_back_to_front() {
    for dark in [false, true] {
        let t = system(dark);
        for tier in TIERS {
            let stored = t.tiers.of(tier);
            let expected: Vec<_> = stored.iter().rev().copied().collect();
            let kit = t
                .kit
                .shadow_layers(stored)
                .fold(rune::el(), rune::El::box_shadow);
            assert_eq!(presented(kit), expected, "Kit {dark}/{tier:?}");
            assert_eq!(
                presented(t.elevate(rune::el(), tier)),
                expected,
                "OWN {dark}/{tier:?}"
            );
        }
    }
}

#[test]
fn forced_colors_drop_shadows_from_every_tier() {
    for dark in [false, true] {
        let t = Tokens::resolve(&Inputs {
            forced: Some(forced::Forced::from(
                crate::test_support::visual::forced_colors(dark),
            )),
            ..Inputs::system(dark)
        });
        for tier in TIERS {
            assert!(presented(t.elevate(rune::el(), tier)).is_empty());
            assert!(presented(t.elevate_panel(rune::el(), tier)).is_empty());
        }
    }
}
