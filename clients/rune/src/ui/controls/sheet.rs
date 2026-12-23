//! The one modal sheet: a panel over the scrim every modal sits on, its
//! title and close in a header, a scrolling body, and a foot. On a phone
//! a sheet that has a bottom form rests on the bottom edge instead.

use crate::ui::controls::{Ground, Surface};
use std::borrow::Cow;
use std::rc::Rc;

use rune::{Color, El, Tx, col, el, row};

use super::{CloseAt, Level, Rule, close_button, footer_hints, heading, held};
use crate::desk::Desk;
use crate::desk::phone::dismiss::Bottom;
use crate::ui::phone::sheet::{BottomSheet, bottom};
use crate::ui::tokens::{Paint, SHEET, SheetWidth, Tokens};

/// A modal sheet (OWN). Kit `Dialog` cannot hold its top offset, footer
/// rule or scrolling body, so phux keeps its own on tokens, with Rune's
/// `.modal` for the focus trap, Escape and its return.
///
/// `{key}` keys the panel, `{key}-scrim` what it sits on, `{key}-close`
/// its close (unless a desktop prompt names it), and `{key}-header-rule`
/// and `{key}-footer-rule` its rules.
pub(crate) struct Sheet {
    key: &'static str,
    title: Cow<'static, str>,
    close: Rc<dyn Fn(&mut Desk)>,
    close_as: Option<(&'static str, &'static str)>,
    width: SheetWidth,
    bottom: Option<Bottom>,
    aside: Option<El>,
    hints: Vec<(&'static str, &'static str)>,
    foot: Option<El>,
    glass: bool,
    fill: Option<Color>,
    fixed_h: Option<f32>,
    flush: bool,
    escape: Option<fn(&mut Desk, &mut Tx)>,
    dress: Option<fn(El) -> El>,
}

impl Sheet {
    /// A `width` sheet named `title` that `close` dismisses: by its close,
    /// by Escape and by a press on the scrim.
    pub(crate) fn new(
        key: &'static str,
        title: impl Into<Cow<'static, str>>,
        width: SheetWidth,
        close: impl Fn(&mut Desk) + 'static,
    ) -> Self {
        Self {
            key,
            title: title.into(),
            close: Rc::new(close),
            close_as: None,
            width,
            bottom: None,
            aside: None,
            hints: Vec::new(),
            foot: None,
            glass: false,
            fill: None,
            fixed_h: None,
            flush: false,
            escape: None,
            dress: None,
        }
    }

    /// A dialogue: a compact glass sheet that asks one thing, as an
    /// extension's or a Lua script's prompt does. It says only its title,
    /// its body and the keys that answer it; `close` is how it is declined.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub(crate) fn dialogue(
        key: &'static str,
        title: impl Into<Cow<'static, str>>,
        close: impl Fn(&mut Desk) + 'static,
    ) -> Self {
        Self::new(key, title, SheetWidth::Compact, close).glass()
    }

    /// Key the close `key` and name it `name` for a screen reader, where
    /// the sheet's close is known by a name of its own.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub(crate) const fn close_as(mut self, key: &'static str, name: &'static str) -> Self {
        self.close_as = Some((key, name));
        self
    }

    /// On a phone, rest on the bottom edge as `which` (the keyboard's
    /// room above it, a swipe down to close). Without it a sheet keeps its
    /// desktop form on every window.
    pub(crate) const fn bottom(mut self, which: Bottom) -> Self {
        self.bottom = Some(which);
        self
    }

    /// Something between the title and the close: an action, a caption.
    pub(crate) fn aside(mut self, aside: El) -> Self {
        self.aside = Some(aside);
        self
    }

    /// The keys that work here, taught in the foot. A phone has no keys to
    /// teach, so its sheet leaves them out.
    pub(crate) fn hints(mut self, hints: Vec<(&'static str, &'static str)>) -> Self {
        self.hints = hints;
        self
    }

    /// What the foot holds besides its hints: the sheet's actions.
    pub(crate) fn foot(mut self, foot: El) -> Self {
        self.foot = Some(foot);
        self
    }

    /// Glass over the window where the look puts it, as the palette's.
    pub(crate) const fn glass(mut self) -> Self {
        self.glass = true;
        self
    }

    /// Fill the panel with `fill` rather than the overlay layer.
    pub(crate) const fn fill(mut self, fill: Color) -> Self {
        self.fill = Some(fill);
        self
    }

    /// Take `height` (or what the window has) whatever the body holds,
    /// and leave the body to lay out and scroll its own parts.
    pub(crate) const fn fixed(mut self, height: f32) -> Self {
        self.fixed_h = Some(height);
        self
    }

    /// Let the body run to the panel's edges, for one that divides itself
    /// into panes: Changes' files beside its diff.
    pub(crate) const fn flush(mut self) -> Self {
        self.flush = true;
        self
    }

    /// What Escape and a press on the scrim do instead of the close, with
    /// the change's `Tx`: Settings clears a search before it closes.
    pub(crate) fn escape(mut self, escape: fn(&mut Desk, &mut Tx)) -> Self {
        self.escape = Some(escape);
        self
    }

    /// A last touch to the panel itself: the grant sheet reports where it
    /// lies, so the window can dock System Settings beside it.
    pub(crate) fn dress(mut self, dress: fn(El) -> El) -> Self {
        self.dress = Some(dress);
        self
    }

    /// The sheet around `body`, in the form `desk`'s window takes. The
    /// header and the foot always show, down to the smallest window; the
    /// body scrolls when the window can't hold it.
    pub(crate) fn build(self, desk: &Desk, body: El, t: &Tokens) -> El {
        match self.bottom.filter(|_| desk.phone.is_some()) {
            Some(which) => self.phone(desk, which, body, t),
            None => self.desktop(desk, body, t),
        }
    }

    fn phone(self, desk: &Desk, which: Bottom, body: El, t: &Tokens) -> El {
        let inset = crate::ui::tokens::phone::page_margin();
        let sheet = BottomSheet {
            which,
            title: self.title,
            close: self.close,
            body: col().w_full().px(inset).py(t.space.s3).child(body),
            foot: self.foot,
        };
        bottom(desk, sheet, t)
    }

    fn desktop(mut self, desk: &Desk, body: El, t: &Tokens) -> El {
        let header = self.header(t);
        let foot = self.footer(t);
        let body = self.body(body, t);
        let panel = col()
            .key(self.key)
            // A narrow window (the phone form) takes what it has.
            .w_full()
            .max_w(self.width.max())
            .min_h(0.0)
            .radius(t.radius.lg)
            .clip_rounded(t.radius.lg)
            .transition(crate::ui::motion::family::dialog(t))
            .child(header)
            .child(Rule::Muted.line(t).key(format!("{}-header-rule", self.key)))
            .child(body)
            .children(foot);
        let panel = match self.fixed_h {
            Some(height) => panel.h_full().max_h(height),
            None => panel.shrink().max_h(SHEET.max_h),
        };
        let panel = self.surface(desk, t).dress(panel, t);
        let panel = match self.dress {
            Some(dress) => dress(panel),
            None => panel,
        };
        self.place(desk, panel, t)
    }

    /// The title, then `aside` and the close at the trailing edge.
    fn header(&mut self, t: &Tokens) -> El {
        let s = &t.space;
        let (key, name) = match self.close_as {
            Some((key, name)) => (key.to_owned(), name),
            None => (format!("{}-close", self.key), "Close"),
        };
        let close = Rc::clone(&self.close);
        let close = close_button(key, name, CloseAt::Card, t, move |d| close(d))
            .min_w(s.touch_min)
            .min_h(s.touch_min)
            .radius(t.radius.full);
        row()
            .w_full()
            .min_h(s.s12)
            .pl(s.sheet_pad)
            .pr(s.s1)
            .gap(s.s2)
            .items_center()
            .child(heading(Level::Title, self.title.clone(), false, t))
            .child(el().grow(1.0))
            .children(self.aside.take())
            .child(close)
    }

    /// The body, inset from the panel's edges (unless flush) and scrolling
    /// under a fade that says there is more; a fixed sheet's lays out and
    /// scrolls its own parts.
    fn body(&self, body: El, t: &Tokens) -> El {
        let s = &t.space;
        if self.fixed_h.is_some() {
            return body.w_full().grow(1.0).min_h(0.0);
        }
        let body = if self.flush {
            body
        } else {
            col().w_full().px(s.sheet_pad).py(s.s3).child(body)
        };
        col()
            .w_full()
            .shrink()
            .min_h(0.0)
            .scroll(rune::ScrollSpec {
                stick_bottom: false,
            })
            .scroll_edge_fade(s.s6)
            .scroll_margin(s.s6)
            .child(body)
    }

    /// The foot under its rule: the keys that work on the leading edge,
    /// the sheet's actions on the trailing one.
    fn footer(&mut self, t: &Tokens) -> Option<El> {
        let s = &t.space;
        let hints = (!self.hints.is_empty()).then(|| footer_hints(&self.hints, t));
        let actions = self.foot.take();
        if hints.is_none() && actions.is_none() {
            return None;
        }
        let foot = row()
            .w_full()
            .px(s.sheet_pad)
            .py(s.s2)
            .gap(s.s3)
            .flex_wrap()
            .items_center()
            .children(hints)
            .child(el().grow(1.0))
            .children(actions);
        Some(
            col()
                .w_full()
                .child(Rule::Muted.line(t).key(format!("{}-footer-rule", self.key)))
                .child(foot),
        )
    }

    /// The panel as a dialog: glass where the look puts it, else opaque
    /// (the overlay layer, or the sheet's own fill), since most sheets
    /// hold long reading.
    fn surface(&self, desk: &Desk, t: &Tokens) -> Surface {
        let dialog = Surface::dialog(t, desk.phone.is_some());
        if self.glass {
            return dialog;
        }
        let fill = self.fill.unwrap_or_else(|| t.roles.layer.overlay.paint());
        dialog.ground(Ground::Fill(fill))
    }

    /// The panel on the scrim, `SHEET.top` down when the window has room.
    fn place(self, desk: &Desk, panel: El, t: &Tokens) -> El {
        let s = &t.space;
        let base = col()
            .key(format!("{}-scrim", self.key))
            .py(s.s4)
            .px(s.s4)
            .items_center();
        let content = [el().grow(1.0).max_h(SHEET.top - s.s4), panel];
        let key = format!("{}-modal", self.key);
        let close = self.close;
        let close = move |d: &mut Desk| close(d);
        let held = held(desk, &key, base, content, &self.title, Some(close), t);
        match self.escape {
            Some(escape) => held.modal_tx(true, escape),
            None => held,
        }
    }
}
