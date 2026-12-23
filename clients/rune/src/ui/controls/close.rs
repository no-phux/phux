//! The one close button: the cross, sized and reached for where it
//! stands. A tab's and a row's wait for the pointer, since the arrows or a
//! chord close them from the keyboard; a card's is in the Tab order.

use rune::El;
use rune_kit::{ControlSize, IconButton, IconButtonVariant};

use crate::desk::Desk;
use crate::ui::icons;
use crate::ui::tokens::Tokens;

/// Where a close button stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CloseAt {
    /// On a tab: in the tab's small slot, with the tab's own ink.
    Tab,
    /// Beside a list row's name: muted, since one sits on every header,
    /// at the pointer's least target.
    Row,
    /// On a card or a bar: a toast, a popup, find, an update.
    Card,
    /// On a phone's card: a whole touch target.
    Touch,
}

impl CloseAt {
    const fn variant(self) -> IconButtonVariant {
        match self {
            Self::Row => IconButtonVariant::GhostMuted,
            Self::Touch => IconButtonVariant::Neutral,
            Self::Tab | Self::Card => IconButtonVariant::Ghost,
        }
    }

    const fn pointer_only(self) -> bool {
        matches!(self, Self::Tab | Self::Row)
    }

    /// The button at this place, with the token glyph size its slot asks
    /// for and its hit box on the token grid. Row and card keep the kit's
    /// own glyph so the muted row action still brightens under the pointer.
    fn button(self, icon: &'static rune::Icon, name: String, t: &Tokens) -> IconButton {
        let button = match self {
            Self::Tab => {
                let glyph = t.icon.size.xs;
                IconButton::from_el_with(move |ink: rune::Color| rune::icon(icon, glyph).color(ink))
                    .control_size(ControlSize::Mini)
                    .side(t.icon.button.sm)
            }
            Self::Row => IconButton::new(icon)
                .control_size(ControlSize::Regular)
                .side(t.space.pointer_min),
            Self::Card => IconButton::new(icon).control_size(ControlSize::Regular),
            Self::Touch => {
                let glyph = t.icon.size.lg;
                IconButton::from_el_with(move |ink: rune::Color| rune::icon(icon, glyph).color(ink))
                    .control_size(ControlSize::ExtraLarge)
                    .side(t.space.touch_min)
            }
        };
        button.variant(self.variant()).label(name)
    }

    /// The corner each place rounds to, and the touch form's continuous
    /// curves where a whole target sits on a phone.
    fn sized(self, e: El, t: &Tokens) -> El {
        let e = match self {
            Self::Tab => e.radius(t.radius.xs),
            Self::Row | Self::Card => e.radius(t.radius.sm),
            Self::Touch => e.radius(t.radius.full),
        };
        if matches!(self, Self::Touch) || t.touch() {
            e.continuous_corners()
        } else {
            e
        }
    }
}

/// A close button keyed `key` at `place`. `name` is what it does ("Close
/// tab", "Dismiss"), spoken and shown as its tooltip.
pub(crate) fn close_button(
    key: impl rune::IntoMemoKey,
    name: impl Into<String>,
    place: CloseAt,
    t: &Tokens,
    press: impl Fn(&mut Desk) + 'static,
) -> El {
    icon_control(&icons::CLOSE, key, name.into(), place, t, press)
}

/// Another action beside a list row's name, in the close button's slot and
/// ink (a session header's new terminal). `name` is spoken and shown.
pub(crate) fn row_action(
    icon: &'static rune::Icon,
    key: impl rune::IntoMemoKey,
    name: impl Into<String>,
    t: &Tokens,
    press: impl Fn(&mut Desk) + 'static,
) -> El {
    icon_control(icon, key, name.into(), CloseAt::Row, t, press)
}

fn icon_control(
    icon: &'static rune::Icon,
    key: impl rune::IntoMemoKey,
    name: String,
    place: CloseAt,
    t: &Tokens,
    press: impl Fn(&mut Desk) + 'static,
) -> El {
    let button = place.button(icon, name.clone(), t);
    let e = place.sized(button.on_press(press).build(&t.kit).key(key), t);
    let e = if place.pointer_only() {
        e.focusable(false)
    } else {
        e
    };
    e.help(name)
}
