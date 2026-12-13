//! One ranked result, in the same anatomy on every row: a mark in a fixed
//! column (an agent's glyph and state for a terminal, a swatch for a
//! theme, a glyph for everything else), the title with its matched
//! characters lit, then on the trailing edge its detail or its keys,
//! what the row is up to (last, as the Sessions page says it), and a
//! check where you already are, in a slot every row of the list keeps.

use phux_protocol::ids::{ResourceId, ResourceKind};
use rune::{El, Span, el, rich, row, text};

use super::super::overlay::{EXTENTS, shortcut_text};
use super::super::state_marks::{face, tells};
use super::super::tile::tile;
use super::super::tokens::{Paint, Tokens};
use super::super::{ListRow, Rhythm, element_keys, icons};
use super::Grid;
use super::marks::{glyph, swatch};
use crate::activity::Mark;
use crate::addressable::{Addressable, Identity};
use crate::desk::Desk;
use crate::palette::{Hit, Item, Target};
use crate::ui::tokens::Voice;

mod session;

/// What every row of one palette draw shares.
pub(super) struct Rows<'a> {
    pub desk: &'a Desk,
    pub t: &'a Tokens,
    pub grid: Grid,
    /// The keyboard's row: the one Return runs.
    pub picked: usize,
    /// A phone's untouched list has no selection until the keyboard
    /// gives Return a row to run.
    pub show_pick: bool,
    /// The fill under the rows: a status badge is ringed in it.
    pub ground: rune::Color,
    /// Theme rows drop their `Theme:` prefix under a Themes heading or in
    /// the theme picker.
    pub bare_themes: bool,
    /// The most width the trailing words may take, so a long detail never
    /// squeezes the title to nothing; chords keep their own measure.
    pub detail_max: f32,
    pub shown: std::rc::Rc<[Addressable]>,
    pub current_terminal: Option<ResourceId>,
    pub current_session: Option<String>,
    pub kept_theme: Option<&'static str>,
    /// Whether any row of the list can be where you are: then every row
    /// keeps the check's slot, so their trailing edges line up.
    pub checks: bool,
}

impl Rows<'_> {
    /// The row for `hit`, the `index`th of the list.
    pub(super) fn row(&self, hit: &Hit, index: usize) -> El {
        let g = &self.grid;
        let picked = self.picked == index && self.show_pick;
        let (title, matched) = self.shown_title(hit);
        let spans = self.matched(&title, &matched);
        let target = hit.item.target.clone();
        let row = ListRow::new(
            element_keys::palette_row(index),
            title,
            Rhythm::grouped(g.phone),
        )
        .title_key(element_keys::palette_title(index))
        .matched(spans)
        .role("option")
        .label(self.spoken_name(&hit.item))
        .description(self.spoken_detail(&hit.item))
        .leading(g.mark_cell(format!("palette-mark-{index}"), self.mark(hit, picked)))
        .selected(picked)
        .slides("palette-selection")
        .on_press_tx(move |d: &mut Desk, tx| d.palette_run_target(target.clone(), tx));
        // A tab's terminals sit under its heading: their marks in its
        // title's column.
        let row = if hit.item.kind == "pane" {
            row.indent(g.slot + g.gap)
        } else {
            row
        };
        let row = if g.phone {
            let agents = (self.session(&hit.item)).and_then(|s| self.agent_cluster(&s, index));
            let trailing = match (agents, self.check_slot(&hit.item, index)) {
                (Some(agents), check) => Some(
                    rune::row()
                        .items_center()
                        .gap(self.t.space.icon_gap)
                        .child(agents)
                        .children(check),
                ),
                (None, check) => check,
            };
            row.line(self.subtitle(&hit.item)).trailing(trailing)
        } else {
            row.trailing(self.trailing(hit, index))
        };
        row.build(self.t)
    }

    /// A phone row's second line: its detail, then its state in its tone,
    /// in the Sessions page's order; one text that wraps at large sizes
    /// rather than running off the card.
    fn subtitle(&self, item: &Item) -> Option<El> {
        let status = self.status(item);
        let words: Vec<&str> = [Some(self.shown_detail(item)), status.map(|(word, _)| word)]
            .into_iter()
            .flatten()
            .filter(|w| !w.is_empty())
            .collect();
        if words.is_empty() {
            return None;
        }
        let line = words.join(" · ");
        let spans = status.map_or_default(|(word, ink)| {
            vec![Span::new(line.len() - word.len(), line.len()).color(ink)]
        });
        Some(
            rich(line, spans)
                .font(self.grid.ty.caption)
                .color(self.t.roles.text.dim.paint())
                .wrap()
                .w_full()
                .a11y_hidden(),
        )
    }

    /// The title's matched characters, lit in the accent and a step
    /// heavier.
    fn matched(&self, title: &str, matched: &[usize]) -> Vec<Span> {
        let r = &self.t.roles;
        let heavy = self.grid.ty.body.semibold().weight;
        // A grey accent (the house look's, or one that fell back to body
        // text, `Roles::emphasis`) cannot mark a match by its colour: an
        // underline does, beside the heavier weight.
        let underline = grey(r.accent.accent_text).then(|| r.accent.accent_text.paint());
        matched
            .iter()
            .filter_map(|&at| title.char_indices().nth(at))
            .map(|(start, ch)| {
                let mut span = Span::new(start, start + ch.len_utf8())
                    .color(r.accent.accent_text.paint())
                    .weight(heavy);
                span.underline = underline;
                span
            })
            .collect()
    }

    /// The title as drawn, and its matched characters: a theme under a
    /// Themes heading is named without the prefix that heading says.
    fn shown_title(&self, hit: &Hit) -> (String, Vec<usize>) {
        const PREFIX: &str = "Theme: ";
        let title = &hit.item.title;
        let bare = matches!(hit.item.target, Target::Theme(_)) && self.bare_themes;
        title.strip_prefix(PREFIX).filter(|_| bare).map_or_else(
            || (title.clone(), hit.matched.clone()),
            |rest| {
                let skip = PREFIX.chars().count();
                let matched = hit.matched.iter().filter_map(|&at| at.checked_sub(skip));
                (rest.to_owned(), matched.collect())
            },
        )
    }

    /// Where the row is (keys for a command), what it is up to, then the
    /// check's slot.
    fn trailing(&self, hit: &Hit, index: usize) -> El {
        let s = &self.t.space;
        let ink = self.t.roles.text.dim.paint();
        let host = match &hit.item.target {
            Target::Screen(host, _) => Some(host.as_deref().unwrap_or(crate::machines::LOCAL)),
            _ => None,
        };
        let status = self.status(&hit.item);
        let detail = self.shown_detail(&hit.item);
        let agents = (self.session(&hit.item)).and_then(|s| self.agent_cluster(&s, index));
        row()
            .items_center()
            .min_w(0.0)
            .shrink()
            .gap(s.icon_gap)
            .children(
                host.map(|host| {
                    crate::host_color::dot(host, s.s2, self.t.roles.layer.overlay.paint())
                }),
            )
            .children((!detail.is_empty()).then(|| self.detail(&hit.item, detail, ink)))
            .children((status.is_some() && !detail.is_empty()).then(|| self.words("·", ink)))
            .children(status.map(|(word, ink)| {
                text(word)
                    .font(self.grid.ty.caption.medium())
                    .color(ink)
                    .a11y_hidden()
            }))
            .children(agents)
            .children(self.check_slot(&hit.item, index))
    }

    /// The detail as a row draws it: a session that asks for you says so
    /// where its pane count was, and a phone, with no keys to press, keeps
    /// no chords.
    fn shown_detail<'i>(&self, item: &'i Item) -> &'i str {
        let detail = item.detail.as_str();
        if self.grid.phone && details_keys(item, &self.desk.features.keys) {
            return "";
        }
        match self.session(item) {
            Some(state) if self.session_word(&state).is_some() => session::without_count(detail),
            _ => detail,
        }
    }

    /// The check where you are, in a slot every row of a list that can
    /// hold one keeps, empty or not.
    fn check_slot(&self, item: &Item, index: usize) -> Option<El> {
        let size = self.t.icon.size.md;
        let slot = el()
            .key(element_keys::palette_check(index))
            .w(size)
            .center();
        if self.current(item) {
            return Some(
                slot.child(
                    rune::icon(&icons::CHECK, size)
                        .color(self.t.roles.text.dim.paint())
                        .a11y_hidden(),
                ),
            );
        }
        self.checks.then_some(slot.a11y_hidden())
    }

    fn words(&self, words: &str, ink: rune::Color) -> El {
        text(words.to_owned())
            .font(self.grid.ty.caption)
            .color(ink)
            .a11y_hidden()
    }

    /// A command's chord (`⇧⌘P`) in the shortcut voice; other detail (a
    /// session, a pane id, what the row does) in the appropriate text voice.
    fn detail(&self, item: &Item, detail: &str, ink: rune::Color) -> El {
        if details_keys(item, &self.desk.features.keys) {
            return shortcut_text(detail.to_owned(), self.t)
                .truncate()
                .shrink()
                .min_w(0.0);
        }
        detail_text(detail, ink, &self.grid.ty, self.detail_max)
    }

    /// The status mark carries its tone. Only attention also tints the word.
    /// A session says the loudest word its terminals ask for you with.
    fn status(&self, item: &Item) -> Option<(&'static str, rune::Color)> {
        if let Some(state) = self.session(item) {
            return self.session_word(&state);
        }
        let id = terminal_id(item)?;
        let mark = self.desk.activities.mark(id);
        if !tells(mark) {
            return None;
        }
        let f = face(mark, self.t);
        let word = f.word.unwrap_or_else(|| mark.word());
        let ink = if mark.needs_you() {
            f.ink
        } else {
            self.t.roles.text.dim.paint()
        };
        (!word.is_empty()).then_some((word, ink))
    }

    /// What a screen reader names the row: its title, then what it is up
    /// to (`review, needs you`), as the sidebar's rows and the tabs say it.
    fn spoken_name(&self, item: &Item) -> String {
        match self.status(item) {
            Some((word, _)) => format!("{}, {word}", item.title),
            None => item.title.clone(),
        }
    }

    /// The detail a screen reader hears after the name, in the order it
    /// is drawn.
    fn spoken_detail(&self, item: &Item) -> String {
        let current = self.current(item).then_some("current");
        let detail = (!item.detail.is_empty()).then_some(item.detail.as_str());
        let parts: Vec<&str> = [detail, current].into_iter().flatten().collect();
        parts.join(" · ")
    }

    /// Whether the row is where you already are: the terminal on screen,
    /// its session, the theme Escape keeps.
    fn current(&self, item: &Item) -> bool {
        match &item.target {
            Target::Terminal { id, .. } if item.kind != "tab" => {
                self.current_terminal.as_ref() == Some(id)
            }
            Target::Session(name) => self.current_session.as_deref() == Some(name),
            Target::Theme(id) => *id == self.kept_theme,
            _ => false,
        }
    }

    /// What a row is: a terminal's identity and state, a theme's swatch,
    /// or the glyph for what it does.
    fn mark(&self, hit: &Hit, picked: bool) -> El {
        let t = self.t;
        let size = self.mark_size();
        let ink = if picked {
            t.roles.text.text
        } else {
            t.roles.text.dim
        };
        match &hit.item.target {
            Target::Theme(id) => swatch(*id, size, t),
            Target::Terminal { id, .. } => self.identity(&hit.item, id),
            target @ Target::Session(_) => (self.session(&hit.item))
                .and_then(|state| self.session_mark(&state))
                .unwrap_or_else(|| {
                    rune::icon(glyph(target, &hit.item), size)
                        .color(ink.paint())
                        .a11y_hidden()
                }),
            target => rune::icon(glyph(target, &hit.item), size)
                .color(ink.paint())
                .a11y_hidden(),
        }
    }

    /// A glyph's size: the icon tokens already grow with the text.
    const fn mark_size(&self) -> f32 {
        self.t.icon.size.md
    }

    /// A terminal's tile, as the sidebar and the Sessions page draw it: its
    /// agent's glyph, its state's badge, and a tab's stacked edges.
    fn identity(&self, item: &Item, id: &ResourceId) -> El {
        let resource = self.shown.iter().find(|r| &r.id == id);
        let identity = resource.map_or_else(
            || Identity::kind(ResourceKind::Terminal),
            |r| r.presentation(self.desk).identity,
        );
        let tab = item.kind == "tab";
        let mark = if tab {
            Mark::None
        } else {
            self.desk.activities.mark(id)
        };
        tile(
            &identity,
            mark,
            if tab { 2 } else { 1 },
            self.ground,
            self.t,
        )
    }
}

/// Whether `ink` reads as a grey, whose hue cannot set a match apart.
fn grey(ink: phux_design::Rgba8) -> bool {
    /// The widest channel spread (of 255) still read as grey.
    const SPREAD: u8 = 24;
    ink.r.max(ink.g).max(ink.b) - ink.r.min(ink.g).min(ink.b) <= SPREAD
}

/// Whether a row can be where you are: a terminal, a session or a theme.
pub(super) fn can_be_current(item: &Item) -> bool {
    match &item.target {
        Target::Terminal { .. } => item.kind != "tab",
        Target::Session(_) | Target::Theme(_) => true,
        _ => false,
    }
}

fn terminal_id(item: &Item) -> Option<&ResourceId> {
    match &item.target {
        Target::Terminal { id, .. } if item.kind != "tab" => Some(id),
        _ => None,
    }
}

/// Whether an item's detail is its command's chords, not words about it:
/// the built-in ones, or the ones `keys` (the window's `[rune.keys]`) gives.
pub(super) fn details_keys(item: &Item, keys: &crate::keys::Keymap) -> bool {
    let Target::Action(action) = item.target else {
        return false;
    };
    let detail = &item.detail;
    !detail.is_empty()
        && (crate::palette::built_in_keys(item)
            || *detail == keys.hint(action)
            || *detail == keys.hints(action))
}

/// The most width a row's trailing words may take: a share of the panel's
/// real width (its measure, or what a narrow window leaves of it), so a long
/// host or cwd detail never squeezes the title to nothing.
pub(super) fn detail_max(desk: &Desk, width: f32, t: &Tokens) -> f32 {
    if desk.phone.is_some() {
        return 0.0;
    }
    let [window_w, _] = desk.pointer.window;
    let panel = if window_w > 0.0 {
        width.min((window_w - 2.0 * t.space.s3).max(0.0))
    } else {
        width
    };
    panel * EXTENTS.palette_detail_share
}

/// A row's detail in its voices: the session's name in the ui face,
/// a pane id (`@N`) after it as a machine noun, mono with tabular figures.
fn detail_text(
    detail: &str,
    ink: rune::Color,
    ty: &crate::ui::tokens::Type,
    detail_max: f32,
) -> El {
    let words = |w: String, font| text(w).font(font).color(ink).truncate();
    let id = detail.rsplit_once(" · ").filter(|(_, id)| {
        id.strip_prefix('@')
            .is_some_and(|n| n.parse::<u32>().is_ok())
    });
    match id {
        Some((name, id)) => row()
            .items_center()
            .min_w(0.0)
            .child(words(format!("{name} · "), ty.caption).shrink().min_w(0.0))
            .child(words(id.to_owned(), ty.readout))
            .max_w(detail_max)
            .a11y_hidden(),
        None => words(detail.to_owned(), ty.caption)
            .shrink()
            .min_w(0.0)
            .max_w(detail_max)
            .a11y_hidden(),
    }
}
