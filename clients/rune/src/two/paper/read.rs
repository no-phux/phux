//! What a creator wrote, made into what Rune's component is given. That one
//! knows neither who wrote a link nor how it is written, so what acts is
//! marked here with something that nobody else can write.
//!
//! The rules are those of `docs/creator-documents.md`. Every client reads the
//! same cases: `blood/client/paper/acts.json`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::hash::BuildHasher;
use std::ops::Range;
use std::sync::LazyLock;

use rune_markdown::{
    Alignment, Event, HeadingLevel, LinkType, OffsetIter, Options, Parser, Tag, TagEnd,
};

use super::goal::{Goal, Tone, goal_of, tone_of, unescaped};
use super::table::{Cell, Table, Written};

/// Before what acts. It is another one each time the app runs, so no document
/// can have it.
pub(crate) static MARK: LazyLock<String> = LazyLock::new(|| {
    let random = std::hash::RandomState::new().hash_one(0_u8);
    format!("phux{random:016x}")
});
/// After the number of a button.
const END: char = 'z';
/// `<`, as it is written.
const LESS: &str = "&#60;";
/// The link that names a person.
const WHO: &str = "phux:who/";

/// A document as it is shown.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Page {
    pub(crate) parts: Vec<Part>,
    pub(crate) buttons: Vec<Button>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Part {
    Text(Written),
    /// The least heading, such as the date between messages.
    Quiet(Written),
    Table(Table),
}

/// It is known by what it calls.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Button {
    /// Of all buttons in its document only it has that.
    pub(crate) key: String,
    pub(crate) label: String,
    pub(crate) link: String,
}

/// What a link or a picture does to its words.
enum Turn {
    Way,
    Tone(Tone),
    Button,
    /// They are the name of the one who reads.
    You,
    /// It is no link, and its brackets are only that.
    None,
    /// It leads out of phux.
    Out,
    /// The same, and where to is said elsewhere in the document.
    Referred,
    /// A picture of which that is so.
    Picture,
}

/// A link that is being read.
struct Open {
    turn: Turn,
    link: String,
    label: String,
    /// Where its words end in the source, and began in what is made.
    until: usize,
    from: usize,
}

struct Reader<'a> {
    source: &'a str,
    /// How far of it is in `out`.
    at: usize,
    /// Where the last text in it ends.
    text_to: usize,
    /// Whether its creator says that the words are its own.
    own: bool,
    /// How many quotes and pictures it is in, where nothing acts.
    closed: usize,
    is_code: bool,
    /// How many lists and quotes it is in.
    depth: usize,
    /// The links and pictures it is in. `None`: one that stays as it is.
    open: Vec<Option<Open>>,
    /// What is made of the text, or of the cell.
    out: Written,
    /// How its columns stand, and its rows.
    table: Option<(Vec<Alignment>, Vec<Vec<Cell>>)>,
    cell: Option<Cell>,
    /// How many buttons call the same.
    same: BTreeMap<String, usize>,
    you: Option<&'a str>,
    page: Page,
}

/// Where a link of the creator's own leads, from the address that the
/// component has.
pub(crate) fn way(marked: &str) -> Option<Goal> {
    let link = marked.strip_prefix(MARK.as_str())?.strip_prefix(':')?;
    goal_of(link)
}

impl Page {
    /// Words that are all the creator's own, but for what it quotes. `you`:
    /// who reads them.
    pub(super) fn own(source: &str, you: Option<&str>) -> Self {
        // A line may end in ways that a creator doesn't think of when it
        // quotes one.
        let source = visible(&source.replace("\r\n", "\n").replace('\r', " "));
        Reader::new(&source, true, you).read()
    }

    /// Words of anybody: nothing of phux's is in them.
    pub(super) fn of_others(source: &str) -> Self {
        let source = visible(source);
        Reader::new(&source, false, None).read()
    }

    /// The buttons in a text of it, as it is written or drawn, and where.
    pub(crate) fn buttons_in(text: &str) -> impl Iterator<Item = (Range<usize>, usize)> {
        marks_in(text).filter_map(|(at, number)| Some((at, number.parse().ok()?)))
    }

    /// Where something as tall as a button stands in one.
    pub(crate) fn struts_in(text: &str) -> impl Iterator<Item = Range<usize>> {
        let struts = marks_in(text).filter(|(_, number)| number.is_empty());
        struts.map(|(at, _)| at)
    }
}

/// With `<` before it: an address ends there, so none has the mark in it.
fn marked(number: &str) -> String {
    format!("{LESS}{}{number}{END}", *MARK)
}

/// As tall as a button, and as wide as nothing.
pub(super) fn strut() -> String {
    marked("")
}

fn marks_in(text: &str) -> impl Iterator<Item = (Range<usize>, &str)> {
    text.match_indices(MARK.as_str()).filter_map(|(at, mark)| {
        let number = &text[at + mark.len()..];
        let number = &number[..number.find(END)?];
        let end = at + mark.len() + number.len() + END.len_utf8();
        let mut before = ["<", LESS].into_iter();
        let start = before.find_map(|less| text[..at].strip_suffix(less));
        Some((start.map_or(at, str::len)..end, number))
    })
}

fn events(source: &str) -> OffsetIter<'_> {
    // As the component reads it.
    let options =
        Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS;
    Parser::new_ext(source, options).into_offset_iter()
}

impl<'a> Reader<'a> {
    fn new(source: &'a str, own: bool, you: Option<&'a str>) -> Self {
        Self {
            source,
            at: 0,
            text_to: 0,
            own,
            closed: 0,
            is_code: false,
            depth: 0,
            open: Vec::new(),
            out: Written::default(),
            table: None,
            cell: None,
            same: BTreeMap::new(),
            you,
            page: Page::default(),
        }
    }

    fn read(mut self) -> Page {
        for (event, at) in events(self.source) {
            if !self.take_table(&event, &at) {
                self.take_quiet(&event, &at);
                self.take(event, at);
            }
        }
        self.copy(self.source.len());
        self.end_text();
        self.page
    }

    /// What was made so far is a part.
    fn end_text(&mut self) {
        let text = std::mem::take(&mut self.out);
        if !text.source.trim().is_empty() {
            self.page.parts.push(Part::Text(text));
        }
    }

    /// Cut the text around a least heading, which is a part.
    fn take_quiet(&mut self, event: &Event<'_>, at: &Range<usize>) {
        const LEAST: HeadingLevel = HeadingLevel::H6;
        match event {
            Event::Start(Tag::Heading { level: LEAST, .. }) if self.depth == 0 => {
                self.copy(at.start);
                self.end_text();
            }
            Event::End(TagEnd::Heading(LEAST)) if self.depth == 0 => {
                self.copy(at.end);
                let words = std::mem::take(&mut self.out);
                self.page.parts.push(Part::Quiet(words));
            }
            _ => {}
        }
    }

    /// Take the grid of a table that is a part. One in a list or in a quote
    /// stays in its text.
    fn take_table(&mut self, event: &Event<'_>, at: &Range<usize>) -> bool {
        match event {
            Event::Start(Tag::Table(align)) if self.depth == 0 => {
                self.copy(at.start);
                self.end_text();
                self.table = Some((align.clone(), Vec::new()));
            }
            Event::End(TagEnd::Table) => {
                let Some((align, rows)) = self.table.take() else {
                    return false;
                };
                self.page.parts.push(Part::Table(Table::new(&align, rows)));
                self.at = at.end;
            }
            Event::Start(Tag::TableHead | Tag::TableRow) => {
                let Some((_, rows)) = &mut self.table else {
                    return false;
                };
                rows.push(Vec::new());
            }
            Event::Start(Tag::TableCell) if self.table.is_some() => {
                let source = &self.source[at.clone()];
                self.at = at.end - source.trim_start().len();
                self.cell = Some(Cell::default());
            }
            Event::End(TagEnd::TableCell) => {
                let Some(mut cell) = self.cell.take() else {
                    return false;
                };
                self.copy(at.end.max(self.at));
                cell.written = std::mem::take(&mut self.out);
                let len = cell.written.source.trim_end().len();
                cell.written.source.truncate(len);
                if let Some(row) = self.table.as_mut().and_then(|(_, rows)| rows.last_mut()) {
                    row.push(cell);
                }
            }
            _ => return false,
        }
        true
    }

    fn take(&mut self, event: Event<'_>, at: Range<usize>) {
        match event {
            Event::Start(Tag::BlockQuote(_)) => {
                self.closed += 1;
                self.depth += 1;
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                self.closed = self.closed.saturating_sub(1);
                self.depth = self.depth.saturating_sub(1);
            }
            Event::Start(Tag::List(_)) => self.depth += 1,
            Event::End(TagEnd::List(_)) => self.depth = self.depth.saturating_sub(1),
            Event::Start(Tag::Image {
                link_type,
                dest_url,
                ..
            }) => {
                let turn = is_referred(link_type).then_some(Turn::Picture);
                self.enter(turn, &dest_url, "![", at);
                self.closed += 1;
            }
            Event::End(TagEnd::Image) => {
                self.closed = self.closed.saturating_sub(1);
                self.leave(at);
            }
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                ..
            }) => {
                let turn = self.turn_of(link_type, &dest_url);
                self.enter(turn, &dest_url, "[", at);
            }
            Event::End(TagEnd::Link) => self.leave(at),
            Event::Start(Tag::CodeBlock(_)) => self.is_code = true,
            Event::End(TagEnd::CodeBlock) => self.is_code = false,
            // It is as it is written.
            Event::Text(_) if self.is_code => {}
            Event::Text(text) => {
                self.reads(&text, &at);
                self.text(&text, at);
            }
            Event::Code(text) => self.reads(&text, &at),
            Event::SoftBreak | Event::HardBreak => self.reads(" ", &at),
            Event::InlineHtml(text) => {
                self.reads("", &at);
                self.reads_in_cell(&text);
            }
            Event::Start(_) => {}
            _ => self.reads("", &at),
        }
    }

    /// `None`: it stays what it is.
    fn turn_of(&self, written: LinkType, link: &str) -> Option<Turn> {
        if is_referred(written) {
            // In a creator's own what it means may stand in a quote.
            return Some(if self.own { Turn::None } else { Turn::Referred });
        }
        let can_act = self.own && self.closed == 0 && written == LinkType::Inline;
        let turn = can_act.then(|| turn_of(link, self.you)).flatten();
        turn.or_else(|| link.starts_with("http").then_some(Turn::Out))
    }

    /// Words of the links that are open, and of the cell.
    fn reads(&mut self, words: &str, at: &Range<usize>) {
        for open in self.open.iter_mut().flatten() {
            open.label.push_str(words);
            open.until = open.until.max(at.end);
        }
        self.reads_in_cell(words);
    }

    fn reads_in_cell(&mut self, words: &str) {
        let mut turns = self.open.iter().flatten().map(|open| &open.turn);
        let is_replaced = turns.any(|turn| matches!(turn, Turn::Button | Turn::You));
        if let Some(cell) = self.cell.as_mut().filter(|_| !is_replaced) {
            cell.words.push_str(&visible(words));
        }
    }

    /// Some of the source, as it was read. What hides in it as `&#8238;` is
    /// shown, and nothing in it is a formula, as the component would have
    /// `\(x\)` and `$x$`.
    fn text(&mut self, text: &str, at: Range<usize>) {
        let before = &self.source[self.text_to.min(at.start)..at.start];
        let is_escaped = before.ends_with('\\');
        self.text_to = at.end;
        let is_formula = is_escaped && text.starts_with(['[', ']', '(', ')']);
        if !is_formula && !text.contains(|c: char| c == '$' || hides(c)) {
            return;
        }
        self.copy(at.start - usize::from(is_escaped));
        literal(&visible(text), &mut self.out.source);
        self.at = at.end;
    }

    /// Take the source over up to there.
    fn copy(&mut self, to: usize) {
        self.out.source.push_str(&self.source[self.at..to]);
        self.at = to;
    }

    /// `bracket`: what it begins with.
    fn enter(&mut self, turn: Option<Turn>, link: &str, bracket: &str, at: Range<usize>) {
        let Some(turn) = turn else {
            return self.open.push(None);
        };
        self.copy(at.start);
        let is_none = matches!(turn, Turn::None);
        // An address that stands for itself has none.
        let is_bare = !self.source[at.start..].starts_with(bracket);
        let bracket = if is_bare { "" } else { bracket };
        let shown = if is_none { "&#91;" } else { bracket };
        self.out.source.push_str(shown);
        self.at = at.start + bracket.len();
        self.open.push(Some(Open {
            turn,
            link: link.to_owned(),
            label: String::new(),
            until: self.at,
            from: self.out.source.len(),
        }));
    }

    fn leave(&mut self, at: Range<usize>) {
        let Some(open) = self.open.pop().flatten() else {
            return self.reads("", &at);
        };
        match open.turn {
            // What is left of it makes no link that the phone takes.
            Turn::Tone(tone) => {
                self.copy(open.until);
                let words = open.from..self.out.source.len();
                self.out.tones.push((words, tone));
            }
            Turn::Out => self.leads(&open.label, open.link),
            Turn::Way => {
                let to = format!("{}:{}", *MARK, open.link);
                self.lead(open.until, &to, at.end);
                self.leads(&open.label, to);
            }
            Turn::Referred => {
                self.lead(open.until, &open.link, at.end);
                self.leads(&open.label, open.link);
            }
            Turn::Picture => self.lead(open.until, &open.link, at.end),
            Turn::None => {
                self.copy(open.until);
                literal(&self.source[open.until..at.end], &mut self.out.source);
                self.at = at.end;
            }
            Turn::You => {
                self.out.source.truncate(open.from - 1);
                self.out.source.push_str("you");
                self.at = at.end;
                self.reads_in_cell("you");
            }
            Turn::Button => {
                self.out.source.truncate(open.from - 1);
                self.button(&open.label, open.link);
                self.at = at.end;
            }
        }
        // What it stands in goes on behind it.
        self.reads("", &at);
    }

    /// End a link's words, and say where it leads.
    fn lead(&mut self, until: usize, to: &str, end: usize) {
        self.copy(until);
        let _ = write!(self.out.source, "](<{}>)", escaped(to));
        self.at = end;
    }

    fn leads(&mut self, label: &str, to: String) {
        if let Some(cell) = &mut self.cell {
            cell.links.push((visible(label), to));
        }
    }

    fn button(&mut self, label: &str, link: String) {
        let number = self.page.buttons.len();
        self.out.source.push_str(&marked(&number.to_string()));
        let same = self.same.entry(link.clone()).or_default();
        *same += 1;
        self.page.buttons.push(Button {
            key: format!("{same}:{link}"),
            label: visible(label),
            link,
        });
        if let Some(cell) = &mut self.cell {
            cell.buttons.push(number);
        }
    }
}

const fn is_referred(written: LinkType) -> bool {
    matches!(
        written,
        LinkType::Reference | LinkType::Collapsed | LinkType::Shortcut
    )
}

fn turn_of(link: &str, you: Option<&str>) -> Option<Turn> {
    if let Some(name) = link.strip_prefix(WHO) {
        let is_you = you.is_some() && unescaped(name).as_deref() == you;
        return is_you.then_some(Turn::You);
    }
    if let Some(tone) = tone_of(link) {
        return Some(Turn::Tone(tone));
    }
    Some(match goal_of(link)? {
        Goal::Do { .. } => Turn::Button,
        Goal::Block { .. } | Goal::Session(_) => Turn::Way,
    })
}

/// Write `text` so that nothing in it means more than it says.
fn literal(text: &str, to: &mut String) {
    for c in text.chars() {
        if c.is_ascii_punctuation() {
            let _ = write!(to, "&#{};", u32::from(c));
        } else {
            to.push(c);
        }
    }
}

/// To stand between `<` and `>`.
fn escaped(link: &str) -> String {
    let mut out = String::with_capacity(link.len() * 2);
    for c in link.chars() {
        if c.is_ascii_punctuation() {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// What nobody would see, or what changes the order in which a text is read,
/// is shown: a person decides by it.
pub(super) fn visible(words: &str) -> String {
    words.replace(hides, "\u{fffd}")
}

/// As `hides` of `blood/client/paper/clean.blood`. The joiner stays: words and
/// pictures are made with it.
const fn hides(c: char) -> bool {
    match c {
        '\t' | '\n' | '\r' | '\u{200d}' => false,
        _ => matches!(
            c,
            '\0'..' ' | '\u{7f}'..='\u{9f}' | '\u{61c}' | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}'
        ),
    }
}

#[cfg(test)]
mod tests;
