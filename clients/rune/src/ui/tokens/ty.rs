//! The type roles at a text scale and their weight and voice variants.

use phux_design::tokens as tok;
use std::cell::Cell;

use rune::{Family, TextStyle};

use super::MONO;

/// The seven type roles at this window's text scale, plus the
/// machine voice: `mono` (`label` in the chrome's mono face, for machine
/// nouns), `mono_caption` (the same at caption size) and `readout`
/// (`mono_caption` with tabular figures, for numbers that change in place).
#[derive(Debug, Clone, Copy, PartialEq, Hash)]
pub(crate) struct Type {
    pub(crate) micro: TextStyle,
    pub(crate) caption: TextStyle,
    pub(crate) label: TextStyle,
    pub(crate) body: TextStyle,
    pub(crate) lead: TextStyle,
    pub(crate) title: TextStyle,
    pub(crate) display: TextStyle,
    pub(crate) mono: TextStyle,
    pub(crate) mono_caption: TextStyle,
    pub(crate) readout: TextStyle,
}

/// A type role's weight and voice variants, derived here once
/// (emphasis by weight, never size; machine nouns in the mono face). Views
/// call these instead of rebuilding a `TextStyle`.
pub(crate) trait Voice {
    /// The role at `type.weights.semibold`.
    fn semibold(self) -> Self;
    /// The role at `type.weights.medium`, the label weight.
    fn medium(self) -> Self;
    /// The role at `type.weights.regular`, for reading and quiet metadata.
    fn regular(self) -> Self;
    /// The role in the chrome's mono face (`Paper Mono`), for machine
    /// nouns: hosts, pane ids, paths.
    fn machine(self) -> Self;
    /// The role for the machine called `name`: a host name is a machine
    /// noun, in the mono face; this computer's own label ("This Mac") is
    /// words, in the role's face.
    fn host(self, name: &str) -> Self;
    /// The role with tabular figures, for numbers that change in place.
    fn figures(self) -> Self;
    /// The role at `size` points: a sample of a pane's own text, which
    /// follows the terminal's text size rather than the interface's.
    fn at(self, size: f32) -> Self;
}

thread_local! {
    /// iOS Bold Text, for the tokens and view being built.
    static BOLD: Cell<bool> = const { Cell::new(false) };
}

/// Turn Bold Text on or off for what builds next on this thread: every
/// weight a role or a [`Voice`] asks for steps up a stop ([`bolder`]).
/// The tokens set it as they resolve, so a view's own weight calls agree
/// with its roles; the previous setting comes back.
pub(super) fn set_bold(on: bool) -> bool {
    BOLD.replace(on)
}

/// `w` a stop heavier, as iOS Bold Text sets system text: regular to
/// semibold, medium and semibold to bold, bold to extra bold.
pub(crate) fn bolder(w: f32) -> f32 {
    if w < 500.0 {
        w + 200.0
    } else {
        (w + 100.0).clamp(700.0, 800.0).max(w)
    }
}

/// The weight `w` sets at, under Bold Text when it is on.
fn weight(w: u32) -> f32 {
    let w = w as f32;
    if BOLD.get() { bolder(w) } else { w }
}

impl Voice for TextStyle {
    fn semibold(self) -> Self {
        Self {
            weight: weight(tok::TYPE.weights.semibold),
            ..self
        }
    }

    fn medium(self) -> Self {
        Self {
            weight: weight(tok::TYPE.weights.medium),
            ..self
        }
    }

    fn regular(self) -> Self {
        Self {
            weight: weight(tok::TYPE.weights.regular),
            ..self
        }
    }

    fn machine(self) -> Self {
        self.family(MONO)
    }

    fn at(self, size: f32) -> Self {
        Self { size, ..self }
    }

    fn host(self, name: &str) -> Self {
        if name == crate::machines::LOCAL {
            self
        } else {
            self.machine()
        }
    }

    fn figures(self) -> Self {
        self.features("'tnum' 1")
    }
}

impl Type {
    /// The roles from the seven styles, the machine voice derived.
    pub(crate) fn from_roles(
        [micro, caption, label, body, lead, title, display]: [TextStyle; 7],
    ) -> Self {
        Self {
            micro,
            caption,
            label,
            body,
            lead,
            title,
            display,
            mono: label.machine(),
            mono_caption: caption.machine(),
            readout: caption.machine().figures(),
        }
    }
}

impl Type {
    pub(super) fn new(scale: f32) -> Self {
        let r = &tok::TYPE.role;
        let [micro, caption, label, body, lead, title, display] = [
            r.micro, r.caption, r.label, r.body, r.lead, r.title, r.display,
        ]
        .map(|role| style(&role, scale));
        // A caption supports the title. A caller can opt into weight when
        // it is a section heading or an actionable status.
        Self::from_roles([micro, caption.regular(), label, body, lead, title, display])
    }
}

pub(super) fn style(role: &tok::TypeRole, scale: f32) -> TextStyle {
    let size = role.size * scale;
    let features = if role.features.contains(&"tnum") {
        "'tnum' 1"
    } else {
        ""
    };
    TextStyle::new(size, weight(role.weight))
        .lh(role.line_height * scale)
        .tracking(role.tracking_em * size)
        .features(features)
        .family(if role.family == "mono" {
            MONO
        } else {
            Family::Sans
        })
}
