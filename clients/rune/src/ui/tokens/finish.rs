//! One light above the desk. Keys catch it at the shoulder, wells catch it
//! at the lip. Keep the middle clear for the theme's solved text colours.
//! These are paint operations, not new layers in the layout or hit tree.

use std::f32::consts::PI;

use rune::{Color, El};
use rune_kit::ButtonVariant;

use super::{Paint, Tier, Tokens};

#[cfg(test)]
mod tests;

impl Tokens {
    /// Opaque, high-contrast system looks keep their unmodified edges.
    const fn relief(&self) -> bool {
        self.glass_allowed()
    }

    /// The same source, reflected by a dark or pale surface. A small
    /// amount of light goes a long way on a dark, linear-light ground.
    fn light(&self, dark: f32, pale: f32) -> Color {
        if self.dark() {
            self.alpha(self.roles.text.text.paint(), dark * self.depth)
        } else {
            self.alpha(Color::WHITE, pale * self.depth)
        }
    }

    fn shade(&self, dark: f32, pale: f32) -> Color {
        self.alpha(
            Color::BLACK,
            self.depth * if self.dark() { dark } else { pale },
        )
    }

    /// An enamel tile has its own colour, independent of the window's
    /// light/dark mode. Confine the reflection to the two corners so even
    /// a small monochrome glyph sits on its original brand colour.
    pub(crate) fn enamel(&self, face: El) -> El {
        if !self.relief() {
            return face;
        }
        face.linear_gradient(
            PI * 0.82,
            [
                (0.0, self.alpha(Color::WHITE, 0.38)),
                (0.26, Color::TRANSPARENT),
                (0.74, Color::TRANSPARENT),
                (1.0, self.alpha(Color::BLACK, 0.30)),
            ],
        )
        .border_gradient(
            self.space.hairline,
            self.alpha(Color::WHITE, 0.30),
            self.alpha(Color::BLACK, 0.24),
        )
    }

    /// A satin key. The short bevels stay inside the face, including on
    /// the phone's scrolling rail where an outside shadow would be cut off.
    pub(crate) fn key_finish(&self, face: El) -> El {
        if !self.relief() {
            return face;
        }
        face.linear_gradient(
            PI,
            [
                (0.0, self.light(0.07, 0.46)),
                (0.24, Color::TRANSPARENT),
                (0.76, Color::TRANSPARENT),
                (1.0, self.shade(0.30, 0.12)),
            ],
        )
        .border_gradient(
            self.space.hairline,
            self.light(0.16, 0.80),
            self.shade(0.46, 0.22),
        )
    }

    /// Travel by one hairline without moving the surrounding layout.
    pub(crate) fn key_travel(&self, key: El) -> El {
        if self.motion.reduced {
            key
        } else {
            key.press_offset(0.0, self.space.hairline)
        }
    }

    /// Preserve the kit's variant-specific fill, ink, hover and press layers.
    /// The primary action already has a sheen; use its two authored edges.
    pub(crate) fn button_finish(&self, button: El, variant: ButtonVariant, disabled: bool) -> El {
        if disabled || !self.relief() {
            return button;
        }
        let face = match variant {
            ButtonVariant::Submit => button.border_gradient(
                self.space.hairline,
                self.roles.accent.hi.paint(),
                self.roles.accent.lo.paint(),
            ),
            ButtonVariant::Neutral | ButtonVariant::Danger | ButtonVariant::Warning => {
                self.key_finish(button)
            }
            _ => return button,
        };
        self.key_travel(face)
    }

    /// An input sits *below* its panel. This never replaces its control,
    /// invalid or focus border, including when it has a transparent fill.
    pub(crate) fn well(&self, field: El) -> El {
        if !self.relief() {
            return field;
        }
        field.linear_gradient(
            PI,
            [
                (0.0, self.shade(0.44, 0.16)),
                (0.06, self.shade(0.16, 0.05)),
                (0.20, Color::TRANSPARENT),
                (0.90, Color::TRANSPARENT),
                (1.0, self.light(0.045, 0.48)),
            ],
        )
    }

    /// The edge of a selected row catches the light without casting a
    /// shadow over its neighbours or changing its selected wash.
    pub(crate) fn selection_finish(&self, row: El) -> El {
        if !self.relief() {
            return row;
        }
        row.border_gradient(
            self.space.hairline,
            self.light(0.11, 0.80),
            self.shade(0.26, 0.14),
        )
    }

    /// Only the contact shadow under a pane. The independently animated
    /// rim supplies its edge, and the grid paints its own background.
    pub(crate) fn card_lift(&self, card: El) -> El {
        if self.relief() {
            self.elevate_panel(card, Tier::Raised)
        } else {
            card
        }
    }

    /// A matte floating panel has a brighter shoulder and a solid lower
    /// seam. Glass has its own specular treatment and never takes both.
    pub(crate) fn panel_rim(&self, panel: El) -> El {
        let edge = self.roles.border.base.paint();
        if !self.relief() {
            return panel.border(self.space.hairline, edge);
        }
        // In light mode a stronger lower edge would merge with the scrim
        // halfway down the sides. Lighten the shoulder instead.
        let top = if self.dark() {
            self.roles.border.strong
        } else {
            self.roles.border.muted
        };
        panel.border_gradient(self.space.hairline, top.paint(), edge)
    }
}
