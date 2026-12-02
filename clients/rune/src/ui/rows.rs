//! phux's own rows (OWN): what kit `List` and `SidebarRow` cannot
//! express (details, marks, disclosure, drag), built only from tokens.
//! The gallery's states page forces each look with a [`State`]; live rows
//! and tabs are always at rest and wash themselves under the pointer.

#[cfg(test)]
use rune::{Cursor, row, text};
use rune::{El, el};

#[cfg(test)]
use super::tokens::Voice;
use super::tokens::{Paint, Tokens};
#[cfg(test)]
use crate::desk::Desk;

/// A forced interaction state. `Rest` is the live row: it shows
/// hover and press itself. The others paint that state still, for the
/// gallery's `states` page.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "the gallery's states page forces each look")
)]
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

#[cfg_attr(
    not(test),
    allow(dead_code, reason = "the gallery's states page forces each look")
)]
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

#[cfg(test)]
type Press = Box<dyn Fn(&mut Desk)>;

/// One row: an optional leading mark, a title and a detail.
#[cfg(test)]
pub(crate) struct Row {
    key: String,
    title: String,
    detail: Option<String>,
    leading: Option<El>,
    selected: bool,
    current: bool,
    state: State,
    press: Option<Press>,
}

#[cfg(test)]
impl Row {
    pub(crate) fn new(key: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            title: title.into(),
            detail: None,
            leading: None,
            selected: false,
            current: false,
            state: State::Rest,
            press: None,
        }
    }

    /// Secondary copy after the title: an age, a path, a count.
    pub(crate) fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub(crate) fn leading(mut self, mark: El) -> Self {
        self.leading = Some(mark);
        self
    }

    /// The selected row: the one treatment.
    pub(crate) const fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// The keyboard cursor inside a focus group.
    pub(crate) const fn current(mut self, current: bool) -> Self {
        self.current = current;
        self
    }

    pub(crate) const fn state(mut self, state: State) -> Self {
        self.state = state;
        self
    }

    pub(crate) fn on_press(mut self, press: impl Fn(&mut Desk) + 'static) -> Self {
        self.press = Some(Box::new(press));
        self
    }

    pub(crate) fn build(self, t: &Tokens) -> El {
        let r = &t.roles;
        let disabled = self.state == State::Disabled;
        let washed =
            self.selected || self.current || matches!(self.state, State::Hover | State::Press);
        let title_ink = if disabled { r.text.faint } else { r.text.text };
        // Faint never sits on a wash: a washed row promotes it to dim.
        let detail_ink = if washed { r.text.dim } else { r.text.faint };
        let font = if self.selected || self.current {
            t.ty.label.medium()
        } else {
            t.ty.label.regular()
        };
        let mut e = row()
            .key(self.key)
            .w_full()
            .h(t.space.row_h)
            .min_h(t.space.pointer_min)
            .min_w(0.0)
            .px(t.space.row_inset_x)
            .gap(t.space.icon_gap)
            .items_center()
            .radius(t.radius.sm)
            .label(self.title.clone())
            .children(self.leading)
            .child(
                text(self.title)
                    .font(font)
                    .color(title_ink.paint())
                    .truncate()
                    .min_w(0.0)
                    .shrink()
                    .a11y_hidden(),
            )
            .children(self.detail.map(|d| {
                text(d)
                    .font(t.ty.caption)
                    .color(detail_ink.paint())
                    .truncate()
                    .min_w(0.0)
                    .shrink()
                    .a11y_hidden()
            }))
            .child(el().grow(1.0));
        e = wash(e, t, self.selected, self.current, self.state);
        if disabled {
            return e;
        }
        e = e.focusable(true).focus_selected(self.selected);
        match self.press {
            Some(press) if self.state == State::Rest => {
                t.kit.interactive(e).cursor(Cursor::Pointer).on_press(press)
            }
            Some(press) => e.cursor(Cursor::Pointer).on_press(press),
            None => e,
        }
    }
}

/// The row's fill and edge for its selection and forced state.
#[cfg(test)]
fn wash(e: El, t: &Tokens, selected: bool, current: bool, state: State) -> El {
    let base = if selected {
        Base::Selected
    } else if current {
        Base::Current
    } else {
        Base::Plain
    };
    forced_face(e, base, state, t)
}

/// What a gallery row rests on under its forced state.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Base {
    Plain,
    /// The keyboard cursor's row: `wash.current`.
    Current,
    /// The selected row or tab: [`lifted`].
    Selected,
}

/// The states composed in one fixed order, for the gallery's states page:
/// the selected or current base first, the hover or press wash over it,
/// then the invalid edge, which a selection never masks. `Rest` at a
/// selected base is [`lifted`], which live rows and tabs draw, washing
/// themselves under the pointer (`Kit::interactive`); the others are that
/// look held still. Focus draws Rune's own ring, never one painted here:
/// the states page shows it under `Cx::force_focus_rings`.
#[cfg(test)]
pub(crate) fn forced_face(e: El, base: Base, state: State, t: &Tokens) -> El {
    let r = &t.roles;
    let under = match base {
        Base::Plain => None,
        Base::Current => Some(r.wash.current),
        Base::Selected => Some(r.wash.selected),
    };
    let held = match state {
        State::Hover => Some(r.wash.hover),
        State::Press => Some(r.wash.press),
        _ => None,
    };
    let e = match (under, held) {
        (Some(under), Some(held)) => e.fill(t.stack(held, under)),
        (Some(one), None) | (None, Some(one)) => e.fill(one.paint()),
        (None, None) => e,
    };
    let e = if state == State::Invalid {
        e.border(t.space.hairline, r.status.failed.paint())
    } else {
        e
    };
    let e = if base == Base::Selected {
        contrast_cue(e, t)
    } else {
        e
    };
    if state == State::Disabled {
        e.disabled(true)
    } else {
        e
    }
}

/// A flat fill distinguishes selection from hover. Increased contrast also
/// draws a leading mark, which remains visible when forced colours drop fills.
pub(crate) fn lifted(e: El, t: &Tokens) -> El {
    contrast_cue(e.fill(t.roles.wash.selected.paint()), t)
}

/// Under increased contrast, selection's ≥ 3:1 cue: a leading accent bar.
pub(in crate::ui) fn contrast_cue(e: El, t: &Tokens) -> El {
    let r = &t.roles;
    if !t.increased_contrast {
        return e;
    }
    e.child(
        el().pin(Some(0.0), Some(t.space.s1), None, Some(t.space.s1))
            .w(t.space.s0_5)
            .radius(t.radius.full)
            .fill(r.accent.accent.paint())
            .inert()
            .a11y_hidden(),
    )
}

/// A disclosure: pointing on while what it heads is folded or lies
/// elsewhere, down while open. One glyph and one ink, the tertiary ink a
/// system list gives its chevrons, on every surface; each form sizes it
/// to its own grid.
pub(in crate::ui) fn disclosure(folded: bool, size: f32, t: &Tokens) -> El {
    let icon = if folded {
        &super::icons::CHEVRON_RIGHT
    } else {
        &super::icons::CHEVRON
    };
    rune::icon(icon, size)
        .color(t.roles.text.faint.paint())
        .a11y_hidden()
}
