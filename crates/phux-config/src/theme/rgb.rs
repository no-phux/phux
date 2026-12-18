//! An sRGB colour, as a theme file names one.

use serde::{Deserialize, Serialize};

/// An sRGB colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rgb {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
}

impl Rgb {
    /// Parse `#rrggbb` or `#rrggbbaa` (alpha dropped). Anything else is
    /// `None`: Omarchy themes also carry `rgb()` lists and gradient specs
    /// for Hyprland, which are not colours phux paints with.
    #[must_use]
    pub fn parse_hex(text: &str) -> Option<Self> {
        let hex = text.trim().strip_prefix('#')?;
        if hex.len() != 6 && hex.len() != 8 {
            return None;
        }
        let channel = |at: usize| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok();
        Some(Self {
            r: channel(0)?,
            g: channel(2)?,
            b: channel(4)?,
        })
    }

    /// `#rrggbb`, lowercase.
    #[must_use]
    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    /// Linear blend `amount` of the way from `self` to `other`, rounded
    /// like Omarchy's `mix_color`.
    #[must_use]
    pub fn mix(self, other: Self, amount: f64) -> Self {
        let amount = amount.clamp(0.0, 1.0);
        let mix = |a: u8, b: u8| {
            let value = f64::from(b).mul_add(amount, f64::from(a) * (1.0 - amount)) + 0.5;
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "clamped to the channel range first"
            )]
            let channel = value.clamp(0.0, 255.0) as u8;
            channel
        };
        Self {
            r: mix(self.r, other.r),
            g: mix(self.g, other.g),
            b: mix(self.b, other.b),
        }
    }

    /// WCAG 2.1 relative luminance.
    #[must_use]
    pub fn luminance(self) -> f64 {
        let channel = |v: u8| {
            let v = f64::from(v) / 255.0;
            if v <= 0.039_28 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.0722f64.mul_add(
            channel(self.b),
            0.2126f64.mul_add(channel(self.r), 0.7152 * channel(self.g)),
        )
    }

    /// WCAG 2.1 contrast ratio between two colours (`>= 1.0`).
    #[must_use]
    pub fn contrast_ratio(self, other: Self) -> f64 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
}

pub(super) const BLACK: Rgb = Rgb { r: 0, g: 0, b: 0 };
pub(super) const WHITE: Rgb = Rgb {
    r: 255,
    g: 255,
    b: 255,
};
