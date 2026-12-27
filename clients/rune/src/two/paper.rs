//! A block that shows a text: a chat, a board, a folder, a report. Where
//! creators write to a reader, `docs/creator-documents.md` says what that is.

use phux_client_core::blocks::{Own, SessionView};
use phux_client_core::shown::Text;
use phux_protocol::v2::{Attribution, Open, Party, PrincipalId};
use rune_markdown::{Event, LinkType, Options, Parser, Tag, TagEnd};

use super::Two;
use super::pane::Pane;
use crate::links::open::percent_decode;

/// Markdown whose words are all the creator's own.
const OWN: &str = "text/markdown;by=creator";
const MARKDOWN: &str = "text/markdown";
/// What this phone can show, what it shows best first.
pub(super) const FORMATS: &[&str] = &[OWN, MARKDOWN, "text/plain", "text/html", "application/json"];
/// Most of a text that is shown as it is written. It is one run of letters,
/// which is laid out whole.
const MOST_PLAIN: usize = 128 << 10;
/// The link that names a person.
const WHO: &str = "phux:who/";

/// What there is to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Paper {
    Markdown(String),
    /// As it is written.
    Plain(String),
}

impl Paper {
    /// `you`: who reads it, as [`name_of`] has it.
    pub(super) fn read(text: &Text, you: Option<&str>) -> Self {
        let words = text.words();
        match text.format() {
            // A line may end in ways that a creator doesn't think of when it
            // quotes one.
            OWN => {
                let words = words.replace("\r\n", "\n").replace('\r', " ");
                Self::Markdown(named(&visible(&words), you))
            }
            MARKDOWN => Self::Markdown(visible(&words)),
            _ => Self::Plain(visible(begin_of(&words))),
        }
    }
}

/// The reader, as a link to a person names one.
pub(super) fn name_of(you: &Attribution) -> Option<String> {
    let Open::Known(Party::Principal(Open::Known(principal))) = &you.party else {
        return None;
    };
    match principal {
        PrincipalId::Owner => Some("owner".to_owned()),
        PrincipalId::Credential(id) => Some(format!("credential/{id}")),
        PrincipalId::System => None,
    }
}

fn begin_of(words: &str) -> &str {
    &words[..words.floor_char_boundary(MOST_PLAIN)]
}

/// What nobody would see, or what changes the order in which a text is read,
/// is shown: a person decides by it.
fn visible(words: &str) -> String {
    let shown = |c| {
        if hides(c) {
            char::REPLACEMENT_CHARACTER
        } else {
            c
        }
    };
    words.chars().map(shown).collect()
}

/// As `hides` of `blood/client/paper/clean.blood`. The joiner stays: words and
/// pictures are made with it.
const fn hides(c: char) -> bool {
    match c {
        '\t' | '\n' | '\r' => false,
        '\0'..' ' | '\u{7f}'..='\u{9f}' | '\u{61c}' | '\u{feff}' => true,
        '\u{200b}' | '\u{200c}' | '\u{200e}' | '\u{200f}' => true,
        '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' => true,
        _ => false,
    }
}

/// With "you" for the name of the one who reads, where the creator wrote a
/// person's link out itself, outside every quote.
fn named(source: &str, you: Option<&str>) -> String {
    let mut out = String::with_capacity(source.len());
    let mut from = 0;
    let mut quotes = 0_usize;
    for (event, at) in Parser::new_ext(source, Options::ENABLE_TABLES).into_offset_iter() {
        match event {
            Event::Start(Tag::BlockQuote(_)) => quotes += 1,
            Event::End(TagEnd::BlockQuote(_)) => quotes = quotes.saturating_sub(1),
            Event::Start(Tag::Link {
                link_type: LinkType::Inline,
                dest_url,
                ..
            }) if quotes == 0 && is_who(&dest_url, you) => {
                out.push_str(&source[from..at.start]);
                out.push_str("you");
                from = at.end;
            }
            _ => {}
        }
    }
    out.push_str(&source[from..]);
    out
}

fn is_who(link: &str, you: Option<&str>) -> bool {
    let name = link.strip_prefix(WHO).and_then(percent_decode);
    name.is_some() && name.as_deref() == you
}

impl Two {
    /// Whether the block on the screen can be told things.
    pub(crate) fn converses(&self) -> bool {
        let of = |view: &SessionView, own: &Own| {
            let block = view.block(own.focused(view)?)?;
            Some(block.facts.known.converses)
        };
        self.look(of).flatten().unwrap_or_default()
    }

    /// Whether a person writes to it on a line: it converses and has no keys,
    /// as a chat.
    pub(crate) fn has_line(&self) -> bool {
        self.pane.as_ref().is_some_and(Pane::is_told) && self.converses()
    }
}

#[cfg(test)]
mod tests {
    use super::{named, visible};

    #[test]
    fn a_person_is_named_and_the_one_who_reads_is_you() {
        let text = "**[Pat Hall](phux:who/owner)** and [Kim](phux:who/credential/sha256%3Aab)\n\n\
                    > [Lee](phux:who/owner)\n";
        let owner = named(text, Some("owner"));
        assert!(owner.starts_with("**you** and [Kim]"), "{owner}");
        assert!(owner.ends_with("> [Lee](phux:who/owner)\n"), "{owner}");
        let kim = named(text, Some("credential/sha256:ab"));
        assert!(
            kim.contains("[Pat Hall](phux:who/owner)** and you\n"),
            "{kim}"
        );
        assert_eq!(named(text, None), text);
        for text in [
            "`[Lee](phux:who/owner)`",
            "[Lee][a]\n\n[a]: phux:who/owner\n",
            "![Lee](phux:who/owner)",
        ] {
            assert_eq!(named(text, Some("owner")), text);
        }
    }

    #[test]
    fn what_nobody_would_see_is_shown() {
        assert_eq!(
            visible("a\u{202e}b\u{200b}\u{1b}[31m"),
            "a\u{fffd}b\u{fffd}\u{fffd}[31m"
        );
        assert_eq!(visible("👩\u{200d}🚀\tZoë\n"), "👩\u{200d}🚀\tZoë\n");
    }
}
