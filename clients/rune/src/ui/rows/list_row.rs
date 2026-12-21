//! The one list row: a leading mark, a title over its lines, trailing
//! parts, and the one selection, ring and press. Each list picks a
//! [`Rhythm`]; the row's sizes and type come from that rhythm's tokens,
//! so a list never pads or weighs its rows itself.

use rune::{El, Span, TextStyle, col, el, rich, row, text};

use super::{inset_ring, label_font, lifted, out_of_reach};
use crate::desk::Desk;
use crate::ui::controls::Pressable;
use crate::ui::tokens::{Paint, Tokens, Voice};

/// What kind of list a row stands in. Each is one row of sizes and type
/// in [`Rhythm::metrics`]: changing how a list's rows sit is one edit there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Rhythm {
    /// A list you move through: the sidebar, the palette, Machines. It
    /// follows `[sidebar.views] density` (`t.list`).
    List,
    /// A list on a phone, in a sheet that pads it: rows at the touch
    /// height, inset as a desktop's.
    TouchList,
    /// A grouped list on a phone, on a card whose corners clip it: the
    /// palette's results. Rows run to the card's edges and pad their
    /// marks in.
    TouchGrouped,
    /// A form's rows on a card, at the touch target: Settings, pairing.
    Form,
    /// A form's rows on a phone, a type size up.
    TouchForm,
}

impl Rhythm {
    /// A list's rhythm on a desktop or a phone.
    pub(crate) const fn list(phone: bool) -> Self {
        if phone { Self::TouchList } else { Self::List }
    }

    /// A grouped list's rhythm on a desktop or a phone.
    pub(crate) const fn grouped(phone: bool) -> Self {
        if phone {
            Self::TouchGrouped
        } else {
            Self::List
        }
    }

    /// A form's rhythm on a desktop or a phone.
    pub(crate) const fn form(phone: bool) -> Self {
        if phone { Self::TouchForm } else { Self::Form }
    }

    /// The rhythm's sizes and type: the one table.
    pub(crate) fn metrics(self, t: &Tokens) -> Metrics {
        let s = &t.space;
        let phone = || t.phone;
        match self {
            Self::List => Metrics {
                min_h: t.list.row_h,
                py: t.list.row_py,
                pl: s.s1,
                pr: s.s2,
                gap: s.s2,
                lines_gap: s.s0,
                lead_top: Some(s.s0_5),
                radius: t.radius.sm,
                title: t.ty.body.lh(t.ty.label.line_px()),
                detail: t.ty.caption,
                wrap: false,
            },
            Self::TouchList => Metrics {
                min_h: s.row_h_touch,
                py: s.s1,
                pl: s.row_inset_x,
                pr: s.row_inset_x,
                gap: s.s2,
                lines_gap: s.s0_5,
                lead_top: None,
                radius: t.radius.sm,
                title: phone().body,
                detail: phone().caption,
                wrap: true,
            },
            Self::TouchGrouped => Metrics {
                min_h: s.row_h_touch,
                py: s.s2,
                pl: s.s3 + s.s1,
                pr: s.s3 + s.s1,
                gap: s.s2,
                lines_gap: s.s0_5,
                lead_top: None,
                // A card's corners clip its rows.
                radius: s.s0,
                title: phone().body,
                detail: phone().caption,
                wrap: true,
            },
            Self::Form | Self::TouchForm => Metrics {
                min_h: s.touch_min,
                py: if self == Self::TouchForm { s.s2 } else { s.s3 },
                pl: s.s4,
                pr: s.s4,
                gap: s.s3,
                lines_gap: s.s0_5,
                lead_top: None,
                radius: s.s0,
                title: if self == Self::Form {
                    t.ty.body
                } else {
                    t.ty.lead
                },
                detail: if self == Self::Form {
                    t.ty.caption
                } else {
                    t.ty.body
                },
                wrap: true,
            },
        }
    }
}

/// A rhythm's sizes and type.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Metrics {
    /// The least a row stands.
    pub(crate) min_h: f32,
    pub(crate) py: f32,
    /// Before the leading mark, and after the last trailing part.
    pub(crate) pl: f32,
    pub(crate) pr: f32,
    /// Between the mark, the text and the trailing parts.
    pub(crate) gap: f32,
    /// Between the title and the lines under it.
    lines_gap: f32,
    /// The mark's inset from the top, where it sits on the title's line;
    /// `None` centres it on the row.
    lead_top: Option<f32>,
    radius: f32,
    pub(crate) title: TextStyle,
    detail: TextStyle,
    /// Whether text wraps rather than truncates.
    wrap: bool,
}

type Press = Box<dyn Fn(&mut Desk, &mut rune::Tx)>;

/// One row in a list. Build it with [`ListRow::new`] and the parts it has;
/// its look (sizes, selection, ring, press) is not the caller's to set.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent parts a row may have"
)]
pub(crate) struct ListRow {
    key: String,
    rhythm: Rhythm,
    title: Title,
    aside: Option<El>,
    inline: Option<El>,
    leading: Option<El>,
    lines: Vec<El>,
    trailing: Vec<El>,
    indent: f32,
    disclosure: Option<fn(&Tokens) -> El>,
    flush: bool,
    wrapping: bool,
    selected: bool,
    /// The list whose selection slides between its rows, if it does.
    slides: Option<&'static str>,
    disabled: bool,
    press: Option<Press>,
    label: Option<String>,
    description: Option<String>,
    help: Option<String>,
    role: Option<&'static str>,
    #[cfg(test)]
    state: super::forced::State,
}

impl ListRow {
    /// A row keyed `key`, named `title`, in a list of `rhythm`.
    pub(crate) fn new(key: impl Into<String>, title: impl Into<String>, rhythm: Rhythm) -> Self {
        Self {
            key: key.into(),
            rhythm,
            title: Title::new(title.into()),
            aside: None,
            inline: None,
            leading: None,
            lines: Vec::new(),
            trailing: Vec::new(),
            indent: 0.0,
            disclosure: None,
            flush: false,
            wrapping: false,
            selected: false,
            slides: None,
            disabled: false,
            press: None,
            label: None,
            description: None,
            help: None,
            role: None,
            #[cfg(test)]
            state: super::forced::State::Rest,
        }
    }

    /// The mark before the title: a tile, a glyph, a dot.
    pub(crate) fn leading(mut self, mark: El) -> Self {
        self.leading = Some(mark);
        self
    }

    /// Keys the title's text, for a test to find it.
    pub(crate) fn title_key(mut self, key: impl Into<String>) -> Self {
        self.title.key = Some(key.into());
        self
    }

    /// The title's matched characters, lit as spans.
    pub(crate) fn matched(mut self, spans: Vec<Span>) -> Self {
        self.title.matched = spans;
        self
    }

    /// The title names a machine, in a machine's voice unless it is this one.
    pub(crate) const fn machine(mut self) -> Self {
        self.title.machine = true;
        self
    }

    /// A value beside the title on its line, wrapping under it when the
    /// row is narrow: a phone's form sets a link's value here.
    pub(crate) fn aside(mut self, value: El) -> Self {
        self.aside = Some(value);
        self
    }

    /// Words after the title on its own line. The title shrinks and
    /// truncates when they leave it too little room; words that should
    /// give way first take a zero basis that grows (`w(0).grow(1)`).
    pub(crate) fn inline(mut self, words: impl Into<Option<El>>) -> Self {
        self.inline = words.into();
        self
    }

    /// Secondary words under the title: an age, a path, what it sets.
    pub(crate) fn detail(self, words: impl Into<String>, t: &Tokens) -> Self {
        let m = self.rhythm.metrics(t);
        let words = text(words.into())
            .font(m.detail)
            .color(t.roles.text.dim.paint());
        let words = if m.wrap {
            words.wrap()
        } else {
            words.truncate()
        };
        self.line(words.w_full().min_w(0.0).a11y_hidden())
    }

    /// A line under the title the list builds itself.
    pub(crate) fn line(mut self, line: impl Into<Option<El>>) -> Self {
        self.lines.extend(line.into());
        self
    }

    /// A part on the trailing edge: a value, a switch, a check, a stripe.
    pub(crate) fn trailing(mut self, part: impl Into<Option<El>>) -> Self {
        self.trailing.extend(part.into());
        self
    }

    /// Room before the mark, for a row nested under another.
    pub(crate) const fn indent(mut self, by: f32) -> Self {
        self.indent = by;
        self
    }

    /// The row opens a page or a sheet: a chevron says so.
    pub(crate) const fn disclosure(self) -> Self {
        self.disclosure_mark(chevron)
    }

    pub(crate) const fn disclosure_mark(mut self, mark: fn(&Tokens) -> El) -> Self {
        self.disclosure = Some(mark);
        self
    }

    /// No inset at the row's edges: a sheet that pads its content already
    /// sets its rows in.
    pub(crate) const fn flush(mut self) -> Self {
        self.flush = true;
        self
    }

    /// Trailing parts wrap onto another line when the row is too narrow
    /// for them, rather than squeezing the title or leaving the row.
    pub(crate) const fn wrapping(mut self) -> Self {
        self.wrapping = true;
        self
    }

    /// The selected row: the one treatment.
    pub(crate) const fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// The selection slides here from the row of `list` that had it, as
    /// one pill ([`super::selection_pill`]), rather than fading between.
    pub(crate) const fn slides(mut self, list: &'static str) -> Self {
        self.slides = Some(list);
        self
    }

    /// A row that takes no press: it stays in the tree, out of reach.
    pub(crate) const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub(crate) fn on_press(self, press: impl Fn(&mut Desk) + 'static) -> Self {
        self.on_press_tx(move |d, _| press(d))
    }

    pub(crate) fn on_press_tx(
        mut self,
        press: impl Fn(&mut Desk, &mut rune::Tx) + 'static,
    ) -> Self {
        self.press = Some(Box::new(press));
        self
    }

    /// What a screen reader names the row, where the title alone is not enough.
    pub(crate) fn label(mut self, words: impl Into<String>) -> Self {
        self.label = Some(words.into());
        self
    }

    /// What a screen reader adds after the name.
    pub(crate) fn description(mut self, words: impl Into<String>) -> Self {
        self.description = Some(words.into());
        self
    }

    pub(crate) fn help(mut self, words: impl Into<String>) -> Self {
        self.help = Some(words.into());
        self
    }

    /// The row's role, where it is more than a button: `option`, `switch`.
    pub(crate) const fn role(mut self, role: &'static str) -> Self {
        self.role = Some(role);
        self
    }

    /// Holds an interaction state still, for the gallery's states page.
    #[cfg(test)]
    pub(crate) const fn state(mut self, state: super::forced::State) -> Self {
        self.state = state;
        // Held disabled, it draws as a disabled row does.
        self.disabled |= matches!(state, super::forced::State::Disabled);
        self
    }

    pub(crate) fn build(self, t: &Tokens) -> El {
        let m = self.rhythm.metrics(t);
        self.build_with(m, t)
    }

    /// Keep the focus, hover and selection contours concentric with an inset tile.
    pub(crate) fn with_radius(self, radius: f32, t: &Tokens) -> El {
        let mut m = self.rhythm.metrics(t);
        m.radius = radius;
        self.build_with(m, t)
    }

    fn build_with(mut self, m: Metrics, t: &Tokens) -> El {
        let base = self.shell(&m);
        let off = self.disabled;
        let base = match (self.selected, self.slides) {
            (selected, Some(list)) => {
                let slot = super::selection_slot(selected, list, m.radius, t);
                base.child(out_of_reach(slot, off, t))
            }
            (true, None) if off => base.child(super::held_selection(m.radius, t)),
            (true, None) => lifted(base, t),
            (false, None) => base,
        };
        // A mark sits on the title's line over a row of several lines;
        // a one-line row centres it.
        let top = m.lead_top.filter(|_| !self.lines.is_empty());
        let lead = (self.leading.take()).map(|mark| match top {
            Some(top) => out_of_reach(mark, off, t).self_start().mt(top),
            None => out_of_reach(mark, off, t),
        });
        // A phone's form keeps its chevron on the title's line, so its help
        // runs the row's whole width; elsewhere it closes the row.
        let (inline, last) = match (self.disclosure, self.rhythm) {
            (None, _) => (None, None),
            // Centred on the title's first line.
            (Some(mark), Rhythm::TouchForm) => {
                let pt = (m.title.line_px() - t.icon.size.md).max(0.0) / 2.0;
                (Some(el().pt(pt).child(mark(t))), None)
            }
            (Some(mark), _) => (None, Some(mark(t))),
        };
        let body = self.body(inline, &m, t);
        let e = base
            .children(lead)
            .child(body)
            // A wrapping row's body keeps its own width: room after it
            // pushes the trailing parts to the edge.
            .children(self.wrapping.then(|| el().grow(1.0)))
            .children(std::mem::take(&mut self.trailing))
            .children(last);
        self.reach(e, t)
    }

    /// The title's line (with what stands beside it) over the row's lines.
    fn body(&mut self, inline: Option<El>, m: &Metrics, t: &Tokens) -> El {
        let title = std::mem::replace(&mut self.title, Title::new(String::new()));
        let after = self.inline.take();
        let fill = !self.wrapping && after.is_none();
        let bold = self.selected && self.slides.is_none();
        let title = title.build(bold, self.disabled, fill, m, t);
        let title = match after {
            Some(after) => row()
                .w_full()
                .min_w(0.0)
                .gap(m.gap)
                .items_center()
                .child(title)
                .child(after),
            None => title,
        };
        let line = title_line(title, self.aside.take(), inline, t);
        let body = if self.wrapping {
            col().min_w(0.0).shrink()
        } else {
            col().grow(1.0).min_w(0.0)
        };
        let off = self.disabled;
        let lines = std::mem::take(&mut self.lines).into_iter();
        body.gap(m.lines_gap)
            .child(line)
            .children(lines.map(|line| out_of_reach(line, off, t)))
    }

    /// What the row answers to: nothing while disabled, else its press, the
    /// ring and the keyboard. Only a row that does something is a Tab stop.
    fn reach(self, e: El, t: &Tokens) -> El {
        #[cfg(test)]
        let e = super::forced::held(e, self.selected, self.state, t);
        #[cfg(test)]
        let disabled = self.disabled || self.state == super::forced::State::Disabled;
        #[cfg(not(test))]
        let disabled = self.disabled;
        if disabled {
            return e.disabled(true);
        }
        let Some(press) = self.press else {
            return e;
        };
        inset_ring(e.focusable(true), t)
            .focus_selected(self.selected)
            .pressable(t)
            .on_press(move |d: &mut Desk, tx: &mut rune::Tx| press(d, tx))
    }

    /// The row itself: its sizes, its corners and what it says.
    fn shell(&mut self, m: &Metrics) -> El {
        let e = row()
            .key(std::mem::take(&mut self.key))
            .w_full()
            .min_w(0.0)
            .min_h(m.min_h)
            .py(m.py)
            .pl(if self.flush { 0.0 } else { m.pl } + self.indent)
            .pr(if self.flush { 0.0 } else { m.pr })
            .gap(m.gap)
            .radius(m.radius)
            .items_center()
            .hover_group()
            .label(
                self.label
                    .take()
                    .unwrap_or_else(|| self.title.words.clone()),
            );
        let e = match self.description.take() {
            Some(words) => e.description(words),
            None => e,
        };
        let e = match self.help.take() {
            Some(words) => e.help(words),
            None => e,
        };
        let e = if self.wrapping { e.flex_wrap() } else { e };
        match self.role {
            Some(role) => e.role(role),
            None => e,
        }
    }
}

/// The title fits its text before the value wraps alongside or below it.
/// A zero-basis grow would squeeze a long title beside its value.
fn title_line(title: El, aside: Option<El>, chevron: Option<El>, t: &Tokens) -> El {
    let line = match aside {
        Some(aside) => row()
            .w_full()
            .gap(t.space.s2)
            .flex_wrap()
            .justify_between()
            .items_center()
            .child(title.w_fit().shrink())
            .child(aside.min_w(0.0).shrink().a11y_hidden()),
        None => title,
    };
    let Some(chevron) = chevron else {
        return line;
    };
    row()
        .w_full()
        .gap(t.space.s3)
        .child(line.grow(1.0).min_w(0.0))
        .child(chevron)
}

/// The disclosure: the row opens a page or a sheet.
fn chevron(t: &Tokens) -> El {
    super::disclosure(true, t.icon.size.md, t)
}

/// A row's title and how it is drawn.
struct Title {
    words: String,
    key: Option<String>,
    matched: Vec<Span>,
    machine: bool,
}

impl Title {
    const fn new(words: String) -> Self {
        Self {
            words,
            key: None,
            matched: Vec::new(),
            machine: false,
        }
    }

    /// The title in the rhythm's type, a step heavier when selected;
    /// faint when the row is out of reach. `fill` spans the body's width,
    /// so a long title wraps or truncates there; else it shrinks with its
    /// line and truncates, as a wrapping row moves its parts, never its
    /// title's words.
    fn build(self, selected: bool, disabled: bool, fill: bool, m: &Metrics, t: &Tokens) -> El {
        let font = label_font(m.title, selected);
        let font = if self.machine {
            font.host(&self.words)
        } else {
            font
        };
        let ink = if disabled {
            t.roles.text.faint
        } else {
            t.roles.text.text
        };
        let title = if self.matched.is_empty() {
            text(self.words)
        } else {
            rich(self.words, self.matched)
        };
        let title = match self.key {
            Some(key) => title.key(key),
            None => title,
        };
        let title = (title.font(font).color(ink.paint()))
            .min_w(0.0)
            .a11y_hidden();
        if !fill {
            return title.shrink().truncate();
        }
        let title = title.w_full();
        if m.wrap {
            title.wrap()
        } else {
            title.truncate()
        }
    }
}
