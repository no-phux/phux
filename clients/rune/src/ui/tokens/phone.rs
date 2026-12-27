//! The phone form factor's tokens: its type roles and
//! page margin at the brand's iOS values, the iOS text size the bridge
//! reports, and the tokens for a terminal ground.
//!
//! The phone's sizes are the tokens' iOS values, which design-gen emits
//! beside the desktop ones (`IOS_TYPE_ROLE`, `IOS_SPACE`).

use std::cell::Cell;
use std::rc::Rc;

use phux_design::{CatalogTheme, Rgb8, Roles, tokens as tok};
use rune::{Color, Cx};

use super::{Form, Inputs, Tokens, Type, forced, style};
use crate::desk::Desk;
use crate::desk::accessibility::ContentSize;
use crate::theme::Theme;

/// The seven roles at the phone's sizes, times `scale`; `mono` is `label`
/// in the chrome's mono face.
pub(crate) fn ty(scale: f32) -> Type {
    let r = &tok::IOS_TYPE_ROLE;
    let roles = [
        r.micro, r.caption, r.label, r.body, r.lead, r.title, r.display,
    ];
    Type::from_roles(roles.map(|r| style(&r, scale)))
}

/// Continuous phone curves, from small details to controls, grouped cards
/// and sheets. A 12-point inset inside a 28-point sheet leaves a 16-point
/// card. Pills use the renderer's half-height clamp.
const RADIUS: tok::Radius = tok::Radius {
    xs: 4.0,
    sm: 8.0,
    md: 12.0,
    lg: 16.0,
    xl: 28.0,
    full: tok::RADIUS.full,
};

const SQUARE_RADIUS: tok::Radius = tok::Radius {
    xs: 0.0,
    sm: 0.0,
    md: 0.0,
    lg: 0.0,
    xl: 0.0,
    full: 0.0,
};

impl Inputs {
    pub(super) fn apply_phone_inks(&self, roles: &mut Roles) {
        if self.form != Form::Phone || self.increased_contrast || self.forced.is_some() {
            return;
        }
        if let Some(theme) =
            super::colors::palette(self).and_then(|t| phux_design::catalog().find(t.id))
        {
            apply_inks(theme, roles);
        }
    }
}

/// The solver already takes the theme's accent. Keep its other inks unless
/// the catalog supplies an alternative that reads on every phone surface.
fn apply_inks(theme: &CatalogTheme, roles: &mut Roles) {
    use super::Paint;
    let readable = |ink: &Rgb8| {
        [roles.layer.ground, roles.layer.raised, roles.layer.overlay]
            .iter()
            .all(|layer| crate::theme::contrast(ink.paint(), layer.paint()) >= 4.5)
    };
    if let Some(quiet) = theme.quiet.filter(readable) {
        roles.text.dim = quiet.opaque();
    }
    if let Some(good) = theme.good.filter(readable) {
        roles.status.done = good.opaque();
    }
}

pub(super) fn form(
    scale: f32,
    bar: f32,
    square: bool,
    finish: Option<&tok::Finish>,
) -> (Type, Type, tok::Radius) {
    let radius = if square {
        SQUARE_RADIUS
    } else {
        finish.map_or(RADIUS, |f| tok::Radius {
            xs: f.icon,
            sm: f.control,
            md: f.control,
            lg: f.panel,
            xl: f.panel,
            full: f.pill,
        })
    };
    (ty(scale), ty(bar), radius)
}

/// A phone page's inset from the screen's edge.
pub(crate) const fn page_margin() -> f32 {
    tok::IOS_SPACE.page_margin
}

/// Shorter than any on-screen keyboard and taller than the shortcuts strip
/// iOS keeps up beside a hardware keyboard.
pub(crate) const fn on_screen_keyboard() -> f32 {
    120.0
}

/// The system contrast, Reduce Motion and text scale the phone's view read
/// on its latest run, for the surfaces it hosts that have no `Cx` (and the
/// host's edge colour).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct System {
    increased_contrast: bool,
    forced: Option<forced::Forced>,
    reduce_motion: bool,
    /// Rune's system text scale (Android's font scale); none before a run.
    text_scale: Option<f32>,
}

thread_local! {
    static SYSTEM: Cell<System> = Cell::new(System::default());
}

/// Note the system contrast and Reduce Motion for this run of the phone's
/// view; every
/// [`Tokens::for_phone`] after it takes it.
pub(crate) fn observe(cx: &Cx<Desk>) {
    SYSTEM.set(System {
        increased_contrast: cx.system_increased_contrast(),
        forced: cx.system_contrast().map(forced::Forced::from),
        reduce_motion: cx.is_reduced_motion(),
        text_scale: Some(cx.system_text_scale()),
    });
}

/// The system text scale the phone's view last read, for the host's poll
/// to follow ([`Desk::follow_text_scale`]).
pub(crate) fn observed_text_scale() -> Option<f32> {
    SYSTEM.get().text_scale
}

/// Which text scale a surface takes: chrome beside the grid is capped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scale {
    Free,
    GridCapped,
}

impl Scale {
    /// The factor for the reported `size`.
    pub(crate) fn of(self, size: ContentSize) -> f32 {
        match self {
            Self::Free => size.factor(),
            Self::GridCapped => size.grid_capped(),
        }
    }
}

impl Tokens {
    /// The phone's tokens: `theme` when its mode is `dark`'s, else
    /// the house look in that mode, at the text size the host reported,
    /// with the observed system contrast and the host's Reduce
    /// Transparency (both in `Desk`). Cached as every `Tokens` is.
    pub(crate) fn for_phone(
        desk: &Desk,
        dark: bool,
        theme: Option<&Theme>,
        scale: Scale,
    ) -> Rc<Self> {
        let system = SYSTEM.get();
        // The view's own weight calls agree with its roles.
        super::ty::set_bold(desk.bold_text());
        Self::resolve(&Inputs {
            form: Form::Phone,
            phone_style: desk.settings.phone_style,
            square_corners: desk.settings.square_phone_corners,
            theme: theme.copied(),
            increased_contrast: system.increased_contrast,
            forced: system.forced,
            reduce_transparency: desk.reduce_transparency(),
            reduce_motion: system.reduce_motion,
            bold_text: desk.bold_text(),
            motion: desk.settings.motion,
            type_scale: scale.of(desk.content_size()),
            ..Inputs::system(dark)
        })
    }

    /// Whether `ground` reads as dark: what mode its controls take.
    pub(crate) fn dark_ground(ground: Color) -> bool {
        crate::theme::on_fill(ground) == Color::WHITE
    }
}

#[cfg(test)]
mod tests {
    use super::super::Voice;
    use super::*;

    #[test]
    fn unreadable_catalog_inks_keep_the_solved_roles() {
        let mut roles = Roles::house(phux_design::Mode::Dark);
        let before = roles;
        let mut theme = phux_design::catalog()
            .find("cyber-terminal")
            .unwrap()
            .clone();
        theme.quiet = Some(roles.layer.raised.rgb());
        theme.good = Some(roles.layer.overlay.rgb());
        apply_inks(&theme, &mut roles);
        assert_eq!(roles, before);
    }

    #[test]
    fn angular_changes_relief_and_geometry_independently_of_the_palette() {
        use crate::desk::PhoneStyle;
        let cyber = crate::theme::find("cyber-terminal").unwrap();
        let inputs = Inputs {
            form: Form::Phone,
            phone_style: PhoneStyle::Angular,
            theme: Some(*cyber),
            ..Inputs::system(true)
        };
        for theme in [None, Some(*cyber), crate::theme::find("nord").copied()] {
            let classic = Tokens::resolve(&Inputs {
                theme,
                phone_style: PhoneStyle::Classic,
                ..inputs
            });
            let angular = Tokens::resolve(&Inputs { theme, ..inputs });
            assert_eq!(classic.roles, angular.roles);
            assert_eq!(classic.radius, RADIUS);
            assert_eq!(angular.radius, SQUARE_RADIUS);
            assert_ne!(classic.version, angular.version);
        }
        let t = Tokens::resolve(&inputs);
        let palette = phux_design::catalog().find(cyber.id).unwrap();
        assert_eq!(Some(t.roles.accent.accent.rgb()), palette.accent);
        assert_eq!(Some(t.roles.accent.accent_text.rgb()), palette.accent);
        assert_eq!(Some(t.roles.text.dim.rgb()), palette.quiet);
        assert_eq!(Some(t.roles.status.done.rgb()), palette.good);
        assert_eq!(t.phone_icon_radius, 0.0);
        assert_eq!(t.kit.radius.md, 0.0);
        assert_eq!(t.tiers, super::super::Tiers::default());
        assert!(t.kit.elevation.knob.is_empty());
        assert!(!t.glass_allowed());
        assert_eq!(t.touch_min(), tok::SPACE.touch_min);
        let reversed = Tokens::resolve(&Inputs {
            dark: false,
            ..inputs
        });
        assert_eq!(reversed.radius, SQUARE_RADIUS);
        assert!(!reversed.dark());
        assert_ne!(reversed.roles.text.dim, t.roles.text.dim);
        let high = Inputs {
            increased_contrast: true,
            ..inputs
        };
        assert_eq!(
            Tokens::resolve(&high).roles.text.dim,
            super::super::solved(&high).text.dim
        );
    }

    #[test]
    fn the_phone_reads_at_its_own_sizes() {
        let ty = ty(1.0);
        // The phone's body is 14, its label 14 and micro the HIG's 11.
        assert!((ty.body.size - 14.0).abs() < f32::EPSILON);
        assert!(ty.label.size > tok::TYPE.role.label.size);
        assert!(ty.micro.size >= 11.0);
        assert!(page_margin() >= 16.0, "a phone page margin is at least 16");
    }

    #[test]
    fn bold_text_steps_every_weight_up_a_stop_and_changes_the_version() {
        let inputs = Inputs {
            form: Form::Phone,
            ..Inputs::system(true)
        };
        let bold = Inputs {
            bold_text: true,
            ..inputs
        };
        let (plain, heavier) = (Tokens::resolve(&inputs), Tokens::resolve(&bold));
        assert_ne!(plain.version, heavier.version, "memos keyed on it rebuild");
        assert!((plain.phone.body.weight - 400.0).abs() < f32::EPSILON);
        assert!((heavier.phone.body.weight - 600.0).abs() < f32::EPSILON);
        assert!(heavier.phone.label.weight > plain.phone.label.weight);
        assert!(
            heavier.ty.title.weight > plain.ty.title.weight,
            "shared views too"
        );
        assert!(
            heavier.kit.ty.ui.weight > plain.kit.ty.ui.weight,
            "and kit controls"
        );
        // A view's own emphasis keeps its step above the text around it.
        let was = super::super::ty::set_bold(true);
        let semibold = plain.phone.body.semibold().weight;
        super::super::ty::set_bold(was);
        assert!((semibold - 700.0).abs() < f32::EPSILON, "{semibold}");
        assert_eq!(
            [400.0, 500.0, 600.0, 700.0, 800.0, 900.0].map(super::super::ty::bolder),
            [600.0, 700.0, 700.0, 800.0, 800.0, 900.0]
        );
    }
}
