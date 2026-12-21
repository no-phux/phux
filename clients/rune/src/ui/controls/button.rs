//! The one button: a kit `Button` (ADOPT) under phux's key, in the Tab
//! order, that grows with the text size instead of clipping its label.

use rune::{Align, El, Icon, TextStyle, text};
use rune_kit::{ButtonVariant, ControlSize};

use crate::ui::tokens::Tokens;

/// The height a kit control needs for its label at this window's text
/// scale: kit control heights are fixed (`AppKit` metrics), so at a larger
/// text size the control grows to its label's `style` line plus `pad`
/// instead of clipping it. At the default scale this is the kit's height.
pub(crate) fn grown(style: TextStyle, pad: f32) -> f32 {
    style.line_px() + pad
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Small,
    Large,
    Hero,
}

/// How big a button is: the kit's control size, and whether it must be a
/// whole touch target. `Small` acts inside a row, `Large` is a sheet's or
/// a form's, `Hero` is a step's one way on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Size {
    step: Step,
    touch: bool,
}

impl Size {
    pub(crate) const SMALL: Self = Self::of(Step::Small);
    pub(crate) const LARGE: Self = Self::of(Step::Large);
    pub(crate) const HERO: Self = Self::of(Step::Hero);

    const fn of(step: Step) -> Self {
        Self { step, touch: false }
    }

    /// At least the 44-point touch target each way when `touch`: a phone's
    /// control, or one a phone also reaches.
    pub(crate) const fn touch(self, touch: bool) -> Self {
        Self {
            step: self.step,
            touch: self.touch || touch,
        }
    }

    const fn control(self) -> ControlSize {
        match self.step {
            Step::Small => ControlSize::Small,
            Step::Large => ControlSize::Large,
            Step::Hero => ControlSize::ExtraLarge,
        }
    }

    /// The least height: the label's line and the kit's padding at this
    /// size, and the touch target where one is due.
    fn least(self, t: &Tokens) -> f32 {
        let s = &t.space;
        let line = match self.step {
            Step::Small => grown(t.ty.caption, s.icon_gap),
            Step::Large => grown(t.ty.body, s.s2),
            Step::Hero => grown(t.ty.body, s.s4),
        };
        if self.touch {
            line.max(s.touch_min)
        } else {
            line
        }
    }

    /// The vertical room a wrapping button keeps around its lines, on the
    /// spacing scale at each size.
    const fn wrap_pad(self, t: &Tokens) -> f32 {
        match self.step {
            Step::Small => t.space.s0_5,
            Step::Large => t.space.s1,
            Step::Hero => t.space.s2,
        }
    }
}

/// A button before it is built, for the few that say more than their
/// label: a chord drawn in it, or a held (disabled) state.
pub(crate) struct Button {
    key: String,
    label: String,
    variant: ButtonVariant,
    size: Size,
    shortcut: Option<String>,
    disabled: bool,
    icon: Option<&'static Icon>,
    capsule: bool,
    wrap_key: Option<String>,
}

impl Button {
    pub(crate) fn new(
        key: impl Into<String>,
        label: impl Into<String>,
        variant: ButtonVariant,
        size: Size,
    ) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            variant,
            size,
            shortcut: None,
            disabled: false,
            icon: None,
            capsule: false,
            wrap_key: None,
        }
    }

    /// A full-round capsule instead of the kit's rounded rectangle: the
    /// shape of a dock's action and of a key chip.
    pub(crate) const fn capsule(mut self) -> Self {
        self.capsule = true;
        self
    }

    /// A glyph before the label, in the variant's own ink.
    pub(crate) const fn icon(mut self, icon: &'static Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// The label wraps (keyed `key`) and the button grows with its lines,
    /// for a large text size where one line no longer fits.
    pub(crate) fn wrapping(mut self, key: impl Into<String>) -> Self {
        self.wrap_key = Some(key.into());
        self
    }

    /// The chord that presses it, drawn in it.
    pub(crate) fn shortcut(mut self, chord: impl Into<String>) -> Self {
        self.shortcut = Some(chord.into());
        self
    }

    /// Held: the kit's disabled look, still in place, never hidden.
    pub(crate) const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub(crate) fn build(self, t: &Tokens) -> El {
        let kit = rune_kit::Button::new(self.label.clone())
            .variant(self.variant)
            .control_size(self.size.control())
            .disabled(self.disabled);
        let kit = match self.icon {
            Some(icon) => kit.icon(icon),
            None => kit,
        };
        let wraps = self.wrap_key.is_some();
        let kit = match self.wrap_key {
            Some(key) => {
                let words = self.label;
                kit.label_with(move |font, ink| {
                    text(words)
                        .key(key)
                        .font(font)
                        .color(ink)
                        .align(Align::Center)
                        .wrap()
                        .min_w(0.0)
                        .shrink()
                })
            }
            None => kit,
        };
        let kit = match self.shortcut {
            Some(chord) => kit.shortcut(chord),
            None => kit,
        };
        let built = kit.build(&t.kit).key(self.key).min_h(self.size.least(t));
        let built = t.button_finish(built, self.variant, self.disabled);
        let built = if t.touch() {
            built.continuous_corners()
        } else {
            built
        };
        let built = if self.capsule {
            built.radius(t.radius.full)
        } else {
            built
        };
        let built = if wraps {
            built.h_fit().py(self.size.wrap_pad(t))
        } else {
            built
        };
        // Rune's disabled state marks accessibility and leaves the Tab order;
        // callers must also omit any press handler chained onto the built El.
        let built = if self.disabled {
            built.disabled(true)
        } else {
            built.focusable(true)
        };
        if self.size.touch {
            built.min_w(t.space.touch_min)
        } else {
            built
        }
    }
}

/// A button: `Submit` is the one primary action in a view, `Outline` the
/// others, `Ghost` a quiet one inside a row, the danger variant one that
/// destroys. Chain its press onto what this returns.
pub(crate) fn button(
    key: impl Into<String>,
    label: impl Into<String>,
    variant: ButtonVariant,
    size: Size,
    t: &Tokens,
) -> El {
    Button::new(key, label, variant, size).build(t)
}
