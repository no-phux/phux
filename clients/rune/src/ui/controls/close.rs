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

    fn sized(self, e: El, t: &Tokens) -> El {
        let s = &t.space;
        match self {
            Self::Tab => e.max_w(t.icon.button.sm).max_h(t.icon.button.sm),
            Self::Row => e.size(s.pointer_min, s.pointer_min).radius(t.radius.sm),
            Self::Touch => e.size(s.touch_min, s.touch_min),
            Self::Card => e,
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
    let button = IconButton::new(icon)
        .variant(place.variant())
        .label(name.clone());
    let button = if place == CloseAt::Tab {
        button.control_size(ControlSize::Small)
    } else {
        button
    };
    let e = place.sized(button.on_press(press).build(&t.kit).key(key), t);
    let e = if place.pointer_only() {
        e.focusable(false)
    } else {
        e
    };
    e.help(name)
}
