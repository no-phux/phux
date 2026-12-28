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

use rune_markdown::{Event, LinkType, OffsetIter, Options, Parser, Tag, TagEnd};

use super::goal::{Goal, Tone, goal_of, tone_of, unescaped};

/// Before what acts. It is another one each time the app runs, so no document
/// can have it.
pub(crate) static MARK: LazyLock<String> = LazyLock::new(|| {
    let random = std::hash::RandomState::new().hash_one(0_u8);
    format!("phux{random:016x}")
});
/// After the number of a button.
const END: char = 'z';
/// The link that names a person.
const WHO: &str = "phux:who/";

/// A document as it is shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Page {
    /// The Markdown.
    pub(crate) source: String,
    /// Which parts of it have a colour by what they mean.
    pub(crate) tones: Vec<(Range<usize>, Tone)>,
    pub(crate) buttons: Vec<Button>,
}

/// It is known by what it calls.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Button {
    /// Of all buttons in its document only it has that.
    pub(crate) key: String,
    pub(crate) label: String,
    pub(crate) link: String,
}

/// What a link of the creator's own does to its words.
enum Turn {
    Way,
    Tone(Tone),
    Button,
    /// They are the name of the one who reads.
    You,
    /// It is no link, and its brackets are only that.
    None,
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
    /// How far of it is in `page`.
    at: usize,
    /// Where the last text in it ends.
    text_to: usize,
    /// Whether its creator says that the words are its own.
    own: bool,
    /// How many quotes and pictures it is in, where nothing acts.
    closed: usize,
    is_code: bool,
    open: Option<Open>,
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

    /// The buttons in a text of it as it is drawn, and where.
    pub(crate) fn buttons_in(text: &str) -> impl Iterator<Item = (Range<usize>, usize)> {
        text.match_indices(MARK.as_str()).filter_map(|(at, mark)| {
            let number = &text[at + mark.len()..];
            let number = &number[..number.find(END)?];
            let end = at + mark.len() + number.len() + END.len_utf8();
            Some((at..end, number.parse().ok()?))
        })
    }
}

fn events(source: &str) -> OffsetIter<'_> {
    // As the component reads it.
    let options =
        Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS;
    Parser::new_ext(source, options).into_offset_iter()
}

impl<'a> Reader<'a> {
    const fn new(source: &'a str, own: bool, you: Option<&'a str>) -> Self {
        Self {
            source,
            at: 0,
            text_to: 0,
            own,
            closed: 0,
            is_code: false,
            open: None,
            same: BTreeMap::new(),
            you,
            page: Page {
                source: String::new(),
                tones: Vec::new(),
                buttons: Vec::new(),
            },
        }
    }

    fn read(mut self) -> Page {
        for (event, at) in events(self.source) {
            self.take(event, at);
        }
        self.copy(self.source.len());
        self.page
    }

    fn take(&mut self, event: Event<'_>, at: Range<usize>) {
        match event {
            Event::Start(Tag::BlockQuote(_) | Tag::Image { .. }) => self.closed += 1,
            Event::End(TagEnd::BlockQuote(_) | TagEnd::Image) => {
                self.closed = self.closed.saturating_sub(1);
                self.reads("", &at);
            }
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                ..
            }) => {
                if let Some(turn) = self.turn_of(link_type, &dest_url) {
                    self.enter(turn, &dest_url, at);
                }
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
            Event::Start(_) => {}
            _ => self.reads("", &at),
        }
    }

    /// `None`: it stays what it is.
    fn turn_of(&self, written: LinkType, link: &str) -> Option<Turn> {
        if !self.own {
            return None;
        }
        match written {
            // What it means may stand in a quote.
            LinkType::Reference | LinkType::Collapsed | LinkType::Shortcut => Some(Turn::None),
            LinkType::Inline if self.closed == 0 => turn_of(link, self.you),
            _ => None,
        }
    }

    /// Words of the link that is open, if one is.
    fn reads(&mut self, words: &str, at: &Range<usize>) {
        if let Some(open) = &mut self.open {
            open.label.push_str(words);
            open.until = open.until.max(at.end);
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
        literal(&visible(text), &mut self.page.source);
        self.at = at.end;
    }

    /// Take the source over up to there.
    fn copy(&mut self, to: usize) {
        self.page.source.push_str(&self.source[self.at..to]);
        self.at = to;
    }

    fn enter(&mut self, turn: Turn, link: &str, at: Range<usize>) {
        self.copy(at.start);
        // Its first bracket.
        let bracket = if matches!(turn, Turn::None) {
            "&#91;"
        } else {
            "["
        };
        self.page.source.push_str(bracket);
        self.at = at.start + 1;
        self.open = Some(Open {
            turn,
            link: link.to_owned(),
            label: String::new(),
            until: self.at,
            from: self.page.source.len(),
        });
    }

    fn leave(&mut self, at: Range<usize>) {
        let Some(open) = self.open.take() else {
            return;
        };
        let to = &mut self.page.source;
        match open.turn {
            // What is left of it makes no link that the phone takes.
            Turn::Tone(tone) => {
                self.copy(open.until);
                let words = open.from..self.page.source.len();
                self.page.tones.push((words, tone));
                return;
            }
            Turn::Way => {
                self.copy(open.until);
                let to = escaped(&open.link);
                let way = format!("](<{}:{to}>)", *MARK);
                self.page.source.push_str(&way);
            }
            Turn::None => {
                self.copy(open.until);
                literal(&self.source[open.until..at.end], &mut self.page.source);
            }
            Turn::You => {
                to.truncate(open.from - 1);
                to.push_str("you");
            }
            Turn::Button => {
                to.truncate(open.from - 1);
                let number = self.page.buttons.len();
                let _ = write!(to, "{}{number}{END}", *MARK);
                let same = self.same.entry(open.link.clone()).or_default();
                *same += 1;
                self.page.buttons.push(Button {
                    key: format!("{same}:{}", open.link),
                    label: visible(&open.label),
                    link: open.link,
                });
            }
        }
        self.at = at.end;
    }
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
