//! The window's design tokens: one object per appearance, built from
//! the design tokens (`phux_design`) and the chosen theme, and wrapping
//! a `rune_kit::Kit` built from the same values.
//!
//! This is an owner path: the raw values and the Rune calls the lints keep
//! out of views (`TextStyle::new`, `El::box_shadow`, `Spring::new`, colour
//! literals) are legal here and nowhere else. Views read `Tokens`.

use crate::num;
use std::cell::RefCell;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use phux_config_core::rune::MotionStyle;
use phux_config_core::views::Density;
use phux_design::tokens as tok;
use phux_design::{Mode, Rgb8, Rgba8, Roles};
use rune::{Color, Cx, El, Family};

use crate::desk::Desk;
use crate::theme::Theme;

mod finish;
mod form;
pub(crate) mod glass;
pub(crate) mod ground;
pub(crate) mod identity;
mod kit;
pub(crate) mod layout;
mod list;
mod motion;
pub(crate) mod phone;
mod status;
#[cfg(test)]
mod tests;
mod tiers;
mod ty;

use crate::desk::PhoneStyle;
pub(crate) use form::Form;
pub(crate) use glass::GlassSurface;
pub(crate) use list::List;
pub(crate) use motion::MotionPairs;
pub(crate) use status::StatusInk;
pub(crate) use tiers::{Tier, Tiers};
use ty::style;
pub(crate) use ty::{Type, Voice};

/// A token colour as Rune paints it: sRGB bytes decoded to linear light,
/// straight alpha. The window blends in sRGB, so a translucent role lands
/// exactly as the brand composited it.
pub(crate) trait Paint {
    fn paint(self) -> Color;
}

impl Paint for Rgba8 {
    fn paint(self) -> Color {
        let rgb = self.rgb();
        // Always sRGB, as authored: Display P3 reads only terminal colours.
        let Color { r, g, b, .. } = crate::grid::srgb(phux_client_runtime::publication::Rgb {
            r: rgb.r,
            g: rgb.g,
            b: rgb.b,
        });
        Color {
            r,
            g,
            b,
            a: f32::from(self.a) / 255.0,
        }
    }
}

impl Paint for Rgb8 {
    fn paint(self) -> Color {
        self.opaque().paint()
    }
}

/// Space between the terminal area's edge and its grid: the terminal's
/// own inset, not chrome spacing.
pub(crate) const TERMINAL_PAD: f32 = 10.0;

/// How much of a terminal, and of the controls that need its server, shows
/// while the link is down (`Desk::offline`): there, but plainly not live.
pub(crate) const OFFLINE_OPACITY: f32 = 0.45;
pub(crate) use layout::{SHEET, SheetWidth};
/// The chrome's mono face (bundled in `grid::FONTS`).
pub(crate) const MONO: Family = Family::Named("Paper Mono");

/// Icon and mark sizes at the chrome's text scale: a
/// mark keeps its size against the label beside it, so the largest text
/// never sets 30 pt words beside 10 pt marks. The 16 pt drawing grid is
/// the icons' coordinate space, not a size, and stays.
fn icon_at(scale: f32) -> tok::Icon {
    let s = |v: f32| (v * scale * 2.0).round() / 2.0;
    let i = tok::ICON;
    tok::Icon {
        size: tok::IconSize {
            xs: s(i.size.xs),
            sm: s(i.size.sm),
            md: s(i.size.md),
            lg: s(i.size.lg),
            xl: s(i.size.xl),
            xxl: s(i.size.xxl),
        },
        grid: i.grid,
        button: tok::IconButton {
            sm: s(i.button.sm),
            md: s(i.button.md),
            lg: s(i.button.lg),
        },
    }
}

/// What a window's tokens depend on: every knob a person or the system
/// turns. Equal inputs share one `Tokens`, and the inputs alone set its
/// [`Tokens::version`], so a knob added here reaches every memo keyed on it.
#[derive(Debug, Clone, Copy, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent system settings, each its own knob"
)]
pub(crate) struct Inputs {
    pub(crate) form: Form,
    pub(crate) phone_style: PhoneStyle,
    pub(crate) square_corners: bool,
    /// The chosen theme, by value: Omarchy swaps palettes under one id.
    pub(crate) theme: Option<Theme>,
    /// The system appearance, which picks the house mode with no theme.
    pub(crate) dark: bool,
    /// The system's forced colours (Windows contrast themes), when on.
    pub(crate) forced: Option<forced::Forced>,
    /// `Settings.glass`, 0 to 1.
    pub(crate) glass: f32,
    pub(crate) type_scale: f32,
    pub(crate) increased_contrast: bool,
    pub(crate) reduce_transparency: bool,
    /// The system's Reduce Motion: every spring lands at once
    /// ([`MotionPairs::for_motion`]).
    pub(crate) reduce_motion: bool,
    /// iOS Bold Text: every weight a stop heavier ([`ty::bolder`]).
    pub(crate) bold_text: bool,
    /// `[rune] motion`: Natural, Snappy or Off ([`MotionPairs::for_style`]).
    pub(crate) motion: MotionStyle,
    /// The window has focus. Behind another window, loops that only say
    /// work is under way hold still ([`MotionPairs::breathe`]).
    pub(crate) active: bool,
    /// How tightly the chrome draws (`Desk::density`).
    pub(crate) density: Density,
    /// The system's accent colour, when Settings follows it.
    pub(crate) accent: Option<Rgb8>,
}

impl Hash for Inputs {
    fn hash<H: Hasher>(&self, h: &mut H) {
        // No `..`: a field added to `Inputs` does not build until it is
        // hashed here, so the version can never miss a knob.
        let Self {
            form,
            phone_style,
            square_corners,
            theme,
            dark,
            forced,
            glass,
            type_scale,
            increased_contrast,
            reduce_transparency,
            reduce_motion,
            bold_text,
            motion,
            active,
            density,
            accent,
        } = *self;
        (form, square_corners, theme, dark, forced, density, accent).hash(h);
        phone_style.hash(h);
        motion.hash(h);
        (
            increased_contrast,
            reduce_transparency,
            reduce_motion,
            bold_text,
            active,
        )
            .hash(h);
        [glass, type_scale].map(f32::to_bits).hash(h);
    }
}

impl Inputs {
    /// The inputs a window has with no theme or glass.
    pub(crate) const fn system(dark: bool) -> Self {
        Self {
            form: Form::Desktop,
            square_corners: false,
            phone_style: PhoneStyle::Classic,
            theme: None,
            dark,
            forced: None,
            glass: 0.0,
            type_scale: 1.0,
            increased_contrast: false,
            reduce_transparency: false,
            reduce_motion: false,
            bold_text: false,
            motion: MotionStyle::Natural,
            active: true,
            density: Density::Comfortable,
            accent: None,
        }
    }

    /// The version of the tokens these inputs build: the design tokens'
    /// own version and every input, nothing derived.
    fn version(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        phux_design::DESIGN_VERSION.hash(&mut h);
        self.hash(&mut h);
        h.finish()
    }
}

/// Everything a view styles with.
#[derive(Debug)]
pub(crate) struct Tokens {
    /// Palette, type, radius, motion and elevation for rune-kit components.
    pub(crate) kit: rune_kit::Kit,
    /// The kit the selection controls build with ([`Self::controls`]).
    controls: [rune_kit::Kit; 2],
    /// Every colour role, the variant for increased contrast included.
    pub(crate) roles: Roles,
    /// The form these tokens style: a phone's roles and least press.
    pub(crate) form: Form,
    pub(crate) space: tok::Space,
    pub(crate) radius: tok::Radius,
    /// A phone style can flatten raised surfaces without changing hit sizes.
    depth: f32,
    pub(crate) phone_icon_radius: f32,
    /// A list's rows and gaps at the window's density.
    pub(crate) list: List,
    pub(crate) icon: tok::Icon,
    /// The chrome's type roles at the window's text size: the desktop's,
    /// which a touch form's shared views read a role up.
    pub(crate) ty: Type,
    /// The phone's own type roles (the tokens' iOS values) at the window's
    /// text size, for the views only a phone draws.
    pub(crate) phone: Type,
    /// The roles a phone's bar sets its words in: the phone's, stopped at
    /// the grid's text cap as iOS stops a bar's, so a bar keeps its
    /// controls beside its words at the largest text.
    pub(crate) bar: Type,
    pub(crate) motion: MotionPairs,
    pub(crate) tiers: Tiers,
    pub(crate) status: StatusInk,
    pub(crate) type_scale: f32,
    pub(crate) glass: f32,
    pub(crate) increased_contrast: bool,
    pub(crate) reduce_transparency: bool,
    /// The system's forced colours drew every role.
    pub(crate) forced: bool,
    /// Changes whenever anything a memo reads here does: a hash of the
    /// [`Inputs`] these were built from ([`Inputs::version`]).
    pub(crate) version: u64,
}

mod forced;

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
fn roles_for(inputs: &Inputs) -> Roles {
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

fn solved(inputs: &Inputs) -> Roles {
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

impl Tokens {
    fn build(inputs: &Inputs) -> Self {
        let was = ty::set_bold(inputs.bold_text);
        let built = Self::build_bold(inputs);
        ty::set_bold(was);
        built
    }

    fn build_bold(inputs: &Inputs) -> Self {
        let finish = match inputs.form {
            Form::Phone => tok::finish(inputs.phone_style.id()),
            Form::Desktop => None,
        };
        let roles = roles_for(inputs);
        let scale = inputs.type_scale;
        let bar_scale = scale.min(crate::desk::accessibility::GRID_CAP);
        let ty = Type::new(scale);
        let (phone, bar, radius) = match inputs.form {
            Form::Desktop => (ty, ty, tok::RADIUS),
            Form::Phone => phone::form(scale, bar_scale, inputs.square_corners, finish.as_ref()),
        };
        let depth = finish.as_ref().map_or(1.0, |f| f.depth);
        let motion = MotionPairs::for_window(inputs.motion, inputs.reduce_motion, inputs.active);
        let forced = inputs.forced.is_some();
        // Forced colours drop every shadow.
        let tiers = if forced || depth == 0.0 {
            Tiers::default()
        } else {
            Tiers::new(&roles, depth)
        };
        let mut kit = kit::build(&roles, &tiers, &motion, scale, radius);
        if depth == 0.0 {
            // Rune Kit also supplies its own switch, knob and button shadows.
            kit.elevation = rune_kit::Elevation::default();
        }
        let controls = [false, true].map(|disabled| kit::controls(&kit, &roles, disabled));
        Self {
            kit,
            controls,
            status: StatusInk::new(&roles),
            roles,
            form: inputs.form,
            space: tok::SPACE,
            radius,
            depth,
            phone_icon_radius: if finish.is_some() {
                radius.xs
            } else {
                radius.full
            },
            list: List::at(inputs.density),
            icon: icon_at(scale),
            ty,
            phone,
            bar,
            motion,
            tiers,
            type_scale: scale,
            glass: inputs.glass,
            increased_contrast: inputs.increased_contrast || forced,
            reduce_transparency: inputs.reduce_transparency,
            forced,
            version: inputs.version(),
        }
    }

    /// The tokens for `inputs`, shared with every earlier caller that had
    /// the same: built once, not per frame.
    pub(crate) fn resolve(inputs: &Inputs) -> Rc<Self> {
        const KEEP: usize = 8;
        thread_local! {
            static CACHE: RefCell<Vec<(Inputs, Rc<Tokens>)>> = const { RefCell::new(Vec::new()) };
        }
        CACHE.with_borrow_mut(|cache| {
            if let Some(at) = cache.iter().position(|(k, _)| k == inputs) {
                let hit = cache.remove(at);
                let tokens = Rc::clone(&hit.1);
                cache.insert(0, hit);
                return tokens;
            }
            let tokens = Rc::new(Self::build(inputs));
            cache.insert(0, (*inputs, Rc::clone(&tokens)));
            cache.truncate(KEEP);
            tokens
        })
    }

    /// The desktop window's tokens: the chosen theme, the system
    /// appearance and contrast, the glass setting, the density, and the
    /// system accent when Settings follows it.
    pub(crate) fn for_window(desk: &Desk, cx: &Cx<Desk>) -> Rc<Self> {
        ty::set_bold(false);
        let dark = crate::theme::system_dark(cx.system_dark());
        Self::resolve(&Inputs {
            theme: desk.theme().copied(),
            glass: desk.glass(),
            increased_contrast: cx.system_increased_contrast(),
            forced: cx.system_contrast().map(forced::Forced::from),
            reduce_transparency: desk.reduce_transparency(),
            reduce_motion: cx.is_reduced_motion(),
            motion: desk.settings.motion,
            active: desk.focused,
            type_scale: desk.type_scale(),
            density: desk.density(),
            accent: desk.settings.system_accent.then(|| srgb8(cx.accent())),
            ..Inputs::system(dark)
        })
    }

    /// The terminal's selection colours, as the grid paints them.
    pub(crate) fn selection(&self) -> crate::theme::Selection {
        crate::theme::Selection {
            foreground: self.roles.selection.fg.paint(),
            background: self.roles.selection.bg.paint(),
        }
    }

    /// The look of a button that ends something (§1.10): the kit danger
    /// button, unless the failed tone is a grey quieter than dim text
    /// ([`Roles::recedes`]). Omarchy's Vantablack solves it to `#a4a4a4`,
    /// so Close looked disabled beside a white Cancel. The verb still says
    /// what it does.
    pub(crate) fn danger_button(&self) -> rune_kit::ButtonVariant {
        if self.roles.recedes(self.roles.status.failed) {
            rune_kit::ButtonVariant::Neutral
        } else {
            rune_kit::ButtonVariant::Danger
        }
    }

    /// `e` lifted to `tier`: its shadow layers, rings already coloured.
    pub(crate) fn elevate(&self, e: El, tier: Tier) -> El {
        // Tiers retain CSS front-to-back order, as Kit's elevation does.
        self.tiers
            .of(tier)
            .iter()
            .rev()
            .fold(e, |e, s| e.box_shadow(*s))
    }

    /// `e` lifted to `tier` without the tier's shadow ring, for a panel
    /// that draws its own edge (`Surface`'s rim or outline).
    pub(crate) fn elevate_panel(&self, e: El, tier: Tier) -> El {
        self.tiers
            .of(tier)
            .iter()
            .rev()
            .filter(|shadow| shadow.blur > 0.0)
            .fold(e, |e, s| e.box_shadow(*s))
    }

    /// The kit a switch, checkbox or progress bar builds with: control
    /// boundaries in `border.control`, a checked box in the accent, and a
    /// disabled control's label in `text.faint`.
    pub(crate) const fn controls(&self, disabled: bool) -> &rune_kit::Kit {
        &self.controls[disabled as usize]
    }

    /// `top` over `under`, both translucent, as one fill: the two washes
    /// composited the way the window blends them (in sRGB, straight
    /// alpha), so a held hover over a selection lands as the live one does.
    #[cfg(test)]
    pub(crate) fn stack(top: Rgba8, under: Rgba8) -> Color {
        let (ta, ua) = (f32::from(top.a) / 255.0, f32::from(under.a) / 255.0);
        let a = ta + ua * (1.0 - ta);
        if a <= 0.0 {
            return Color::TRANSPARENT;
        }
        let mix = |t: u8, u: u8| {
            let v = (f32::from(t) * ta + f32::from(u) * ua * (1.0 - ta)) / a;
            num::sat_u8(v.round())
        };
        let (tr, ur) = (top.rgb(), under.rgb());
        Rgb8 {
            r: mix(tr.r, ur.r),
            g: mix(tr.g, ur.g),
            b: mix(tr.b, ur.b),
        }
        .with_alpha_byte(num::sat_u8((a * 255.0).round()))
        .paint()
    }

    /// The radius of a surface nested `inset` inside one of `outer`:
    /// the outer radius minus the inset, so the curves run parallel.
    /// Desktop keeps its minimum corner; phone corners can meet square.
    pub(crate) fn nested(&self, outer: f32, inset: f32) -> f32 {
        let floor = if self.touch() { 0.0 } else { self.radius.xs };
        (outer - inset).max(floor)
    }

    /// The one modal entry: entries scale up from `enter_scale` on the pop
    /// spring, exits fade on its quicker exit, both solid soon
    /// ([`super::motion::solid_soon`]).
    pub(crate) fn enter(&self) -> rune::Transition {
        super::motion::solid_soon(rune::Transition::asymmetric(
            rune::Transition::scale(self.motion.enter_scale).springs(self.motion.pop),
            rune::Transition::opacity().springs(self.motion.pop),
        ))
    }

    /// `c` at opacity `a`, blend-correct (`Kit::alpha`).
    pub(crate) fn alpha(&self, c: Color, a: f32) -> Color {
        self.kit.alpha(c, a)
    }

    /// Whether the window is drawn in its dark mode.
    pub(crate) const fn dark(&self) -> bool {
        self.roles.mode.is_dark()
    }

    /// Whether the text size is large enough that a phone stacks what
    /// would sit side by side and gives words every line they need.
    pub(crate) fn large_text(&self) -> bool {
        self.type_scale >= layout::PHONE.stacked_title_scale
    }
}
