//! A row's interaction states held still, for the gallery's states page.
//! A live row is always at rest and washes itself under the pointer; the
//! page forces each other look onto the same [`ListRow`](super::ListRow).

use rune::El;

use crate::ui::tokens::{Paint, Tokens};

/// A forced interaction state. `Rest` is the live row: it shows hover and
/// press itself. The others paint that state still.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(crate) enum State {
    #[default]
    Rest,
    Hover,
    Press,
    Focus,
    Disabled,
    Invalid,
}

impl State {
    pub(crate) const ALL: [Self; 6] = [
        Self::Rest,
        Self::Hover,
        Self::Press,
        Self::Focus,
        Self::Disabled,
        Self::Invalid,
    ];

    pub(crate) const fn key(self) -> &'static str {
        match self {
            Self::Rest => "rest",
            Self::Hover => "hover",
            Self::Press => "press",
            Self::Focus => "focus",
            Self::Disabled => "disabled",
            Self::Invalid => "invalid",
        }
    }
}

/// The states composed in one fixed order over the row's own look: the
/// hover or press wash over its selection (lifted already), then the
/// invalid edge, which a selection never masks. `Rest` is the live look,
/// so it adds nothing. Focus draws Rune's own ring, never one painted
/// here: the states page shows it under `Cx::force_focus_rings`. Disabled
/// takes the press away here; its look (faint title, dimmed mark, lines
/// and selection) is the live row's own, since `ListRow::state` marks the
/// row disabled.
pub(super) fn held(e: El, selected: bool, state: State, t: &Tokens) -> El {
    let r = &t.roles;
    let wash = match state {
        State::Hover => Some(r.wash.hover),
        State::Press => Some(r.wash.press),
        _ => None,
    };
    let e = match (selected, wash) {
        (true, Some(wash)) => e.fill(Tokens::stack(wash, r.wash.selected)),
        (false, Some(wash)) => e.fill(wash.paint()),
        (_, None) => e,
    };
    let e = if state == State::Invalid {
        e.border(t.space.hairline, r.status.failed.paint())
    } else {
        e
    };
    if state == State::Disabled {
        e.disabled(true)
    } else {
        e
    }
}
