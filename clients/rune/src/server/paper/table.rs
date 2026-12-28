//! A table of a document: as it is, and as the list that a phone shows where
//! it has no room for the columns.

use std::ops::Range;

use rune_markdown::Alignment;

use super::goal::Tone;
use super::read::{Page, strut};

/// Letters of a number that stays before a title.
const SHORT: usize = 4;

/// Markdown, and which parts of it have a colour by what they mean.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Written {
    pub(crate) source: String,
    pub(crate) tones: Vec<(Range<usize>, Tone)>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Cell {
    pub(super) written: Written,
    /// Its words as they are read, without those of its buttons.
    pub(super) words: String,
    pub(super) buttons: Vec<usize>,
    /// What its links say, and where they lead.
    pub(super) links: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Table {
    pub(crate) whole: Written,
    pub(crate) columns: Vec<Column>,
    pub(crate) items: Vec<Item>,
}

/// What needs the most room in a column.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Column {
    pub(crate) head: String,
    pub(crate) words: String,
    pub(crate) buttons: Vec<usize>,
}

/// A row, in a list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Item {
    pub(crate) title: Written,
    pub(crate) line: Written,
    pub(crate) buttons: Vec<usize>,
    pub(crate) links: Vec<(String, String)>,
    /// All of it, to be read aloud.
    pub(crate) spoken: String,
}

impl Written {
    /// Write a part of a cell behind this, where no table is around it.
    fn add(&mut self, from: &Self, mut part: Range<usize>) {
        let base = self.source.len();
        if base == 0 {
            // A button that stood before it leaves a space.
            part.start = part.end - from.source[part.clone()].trim_start().len();
        }
        let words = &from.source[part.clone()];
        // Letters that are written in another way here, in their order.
        let mut others: Vec<(usize, String)> = Vec::new();
        if let Some(at) = block_mark(words).filter(|_| base == 0) {
            others.push((at, format!("&#{};", words.as_bytes()[at])));
        }
        // In a table no bar is without this, in code neither.
        let bars = words.match_indices("\\|");
        others.extend(bars.map(|(at, _)| (at, String::new())));
        let mut done = 0;
        for (at, other) in &others {
            self.source.push_str(&words[done..*at]);
            self.source.push_str(other);
            done = at + 1;
        }
        self.source.push_str(&words[done..]);
        let place = |at: usize| {
            let at = at - part.start;
            let before = others.iter().take_while(|other| other.0 < at);
            before.fold(base + at, |at, (_, other)| at + other.len() - 1)
        };
        let inside = |(at, _): &&(Range<usize>, Tone)| part.start <= at.start && at.end <= part.end;
        let tones = from.tones.iter().filter(inside);
        self.tones
            .extend(tones.map(|(at, tone)| (place(at.start)..place(at.end), *tone)));
    }
}

impl Cell {
    fn is_empty(&self) -> bool {
        self.words.trim().is_empty() && self.buttons.is_empty()
    }

    /// Write its words, without its buttons.
    fn say(&self, to: &mut Written) {
        let mut from = 0;
        for (at, _) in Page::buttons_in(&self.written.source) {
            to.add(&self.written, from..at.start);
            from = at.end;
        }
        to.add(&self.written, from..self.written.source.len());
        to.source.truncate(to.source.trim_end().len());
    }

    /// A number, a sign or a yes, which means something only with its
    /// column's name.
    fn is_bare(&self) -> bool {
        let words = self.words.trim().to_lowercase();
        let is_answer = ["yes", "no", "true", "false", "x"].contains(&&*words);
        self.links.is_empty() && (is_answer || !words.contains(char::is_alphabetic))
    }
}

impl Table {
    /// The first of `rows` has the names. Columns that say nothing in any
    /// other are left out.
    pub(super) fn new(align: &[Alignment], mut rows: Vec<Vec<Cell>>) -> Self {
        for row in &mut rows {
            row.resize_with(align.len(), Cell::default);
        }
        let mut rows = rows.into_iter();
        let head = rows.next().unwrap_or_default();
        let rows: Vec<_> = rows.collect();
        let has = |at: &usize| rows.is_empty() || rows.iter().any(|row| !row[*at].is_empty());
        let kept: Vec<_> = (0..head.len()).filter(has).collect();
        let columns = kept.iter().map(|at| column(&head[*at], &rows, *at));
        Self {
            whole: whole(&head, &rows, &kept, align),
            columns: columns.collect(),
            items: items(&head, &rows, &kept),
        }
    }
}

fn column(head: &Cell, rows: &[Vec<Cell>], at: usize) -> Column {
    let cells = || rows.iter().map(|row| &row[at]);
    let words = cells().max_by_key(|cell| cell.words.chars().count());
    let buttons = cells().max_by_key(|cell| cell.buttons.len());
    Column {
        head: head.words.clone(),
        words: words.map_or_else(String::new, |cell| cell.words.clone()),
        buttons: buttons.map_or_else(Vec::new, |cell| cell.buttons.clone()),
    }
}

fn whole(head: &[Cell], rows: &[Vec<Cell>], kept: &[usize], align: &[Alignment]) -> Written {
    let mut out = Written::default();
    write_row(&mut out, head, kept);
    for at in kept {
        out.source.push_str(match align[*at] {
            Alignment::None => "| --- ",
            Alignment::Left => "| :-- ",
            Alignment::Center => "| :-: ",
            Alignment::Right => "| --: ",
        });
    }
    out.source.push_str("|\n");
    for row in rows {
        write_row(&mut out, row, kept);
    }
    out
}

fn write_row(out: &mut Written, row: &[Cell], kept: &[usize]) {
    let has_buttons = row.iter().any(|cell| !cell.buttons.is_empty());
    for at in kept {
        let cell = &row[*at];
        out.source.push_str("| ");
        let base = out.source.len();
        out.source.push_str(&cell.written.source);
        let tones = cell.written.tones.iter();
        out.tones
            .extend(tones.map(|(at, tone)| (base + at.start..base + at.end, *tone)));
        // So that its words stand on one line with the buttons.
        if has_buttons && cell.buttons.is_empty() && !cell.is_empty() {
            out.source.push_str(&strut());
        }
        out.source.push(' ');
    }
    out.source.push_str("|\n");
}

/// Each row, with the first column that has words as its title.
fn items(head: &[Cell], rows: &[Vec<Cell>], kept: &[usize]) -> Vec<Item> {
    let words = |at: usize| rows.iter().map(move |row| row[at].words.trim());
    let has_letters = |at: &&usize| words(**at).any(|words| words.contains(char::is_alphabetic));
    let is_short = |at: &usize| words(*at).all(|words| words.chars().count() <= SHORT);
    let Some(title) = kept.iter().find(has_letters).or_else(|| kept.first()) else {
        return Vec::new();
    };
    let before = kept.iter().copied().take_while(|at| at < title).last();
    let before = before.filter(is_short);
    let item = |row: &Vec<Cell>| {
        let mut item = Item::default();
        if let Some(at) = before {
            item.add_title(&row[at]);
            let number = 0..item.title.source.len();
            // First, since the last colour of a letter is the one that is drawn.
            item.title.tones.insert(0, (number, Tone::Quiet));
        }
        item.add_title(&row[*title]);
        let others = kept
            .iter()
            .filter(|at| *at != title && Some(**at) != before);
        for at in others {
            item.add(&row[*at], &head[*at]);
        }
        for at in kept {
            item.buttons.extend(&row[*at].buttons);
            item.links.extend(row[*at].links.iter().cloned());
        }
        item
    };
    rows.iter().map(item).collect()
}

/// `between` only where something is before it.
fn part(of: &mut String, between: &str) {
    if !of.is_empty() {
        of.push_str(between);
    }
}

impl Item {
    fn add_title(&mut self, cell: &Cell) {
        let words = cell.words.trim();
        if words.is_empty() {
            return;
        }
        part(&mut self.title.source, " ");
        cell.say(&mut self.title);
        part(&mut self.spoken, " ");
        self.spoken.push_str(words);
    }

    fn add(&mut self, cell: &Cell, head: &Cell) {
        let words = cell.words.trim();
        if words.is_empty() {
            return;
        }
        part(&mut self.line.source, " · ");
        part(&mut self.spoken, ", ");
        let name = head.words.trim();
        if !name.is_empty() {
            self.spoken.push_str(name);
            self.spoken.push(' ');
            if cell.is_bare() {
                head.say(&mut self.line);
                self.line.source.push(' ');
            }
        }
        cell.say(&mut self.line);
        self.spoken.push_str(words);
    }
}

/// Where the sign is that would make more than a line of words of a cell that
/// begins one, as `# `, `- ` or `1. `.
fn block_mark(words: &str) -> Option<usize> {
    let first = words.chars().next()?;
    let after = &words[first.len_utf8()..];
    let is_mark = match first {
        '#' | '>' | '+' | '-' => true,
        '*' | '_' => after.starts_with(' ') || after.chars().all(|c| c == first || c == ' '),
        '~' => after.starts_with("~~"),
        '`' => after.starts_with("``") && !after[2..].contains('`'),
        '[' => after
            .split_once(']')
            .is_some_and(|(_, to)| to.starts_with(':')),
        _ => false,
    };
    if is_mark {
        return Some(0);
    }
    let digits = words.bytes().take_while(u8::is_ascii_digit).count();
    let is_list = digits > 0 && words[digits..].starts_with(['.', ')']);
    is_list.then_some(digits)
}

#[cfg(test)]
mod tests;
