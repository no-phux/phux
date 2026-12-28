use rune_kit::markdown::Rendered;
use rune_markdown::{Event, LinkType, Tag, TagEnd};
use serde::Deserialize;

use super::{MARK, Page, Part, events, visible};
use crate::server::paper::goal::{Goal, Tone, goal_of};
use crate::server::paper::table::Written;

/// One of `blood/client/paper/acts.json`, which `foreign_tests.blood` reads
/// too.
#[derive(Deserialize)]
struct Case {
    text: String,
    #[serde(default)]
    you: Option<String>,
    #[serde(default)]
    acts: Vec<String>,
    #[serde(default)]
    tones: Vec<String>,
    says: Option<String>,
}

fn written(page: &Page) -> Vec<&Written> {
    let parts = page.parts.iter().map(|part| match part {
        Part::Text(text) | Part::Quiet(text) => text,
        Part::Table(table) => &table.whole,
    });
    parts.collect()
}

/// All of it in one, as the component draws it.
fn source(page: &Page) -> String {
    let parts = written(page).into_iter().map(|part| &*part.source);
    parts.collect::<Vec<_>>().join("\n")
}

fn tones(page: &Page) -> Vec<&'static str> {
    let tones = written(page).into_iter().flat_map(|part| &part.tones);
    tones.map(|(_, tone)| name(*tone)).collect()
}

/// What acts in it, in the order in which it stands there.
fn acting(page: &Page) -> Vec<String> {
    let mut acts = Vec::new();
    for (event, _) in events(&source(page)) {
        match event {
            Event::Start(Tag::Link { dest_url, .. }) => {
                let way = dest_url.strip_prefix(&format!("{}:", *MARK));
                acts.extend(way.map(str::to_owned));
            }
            Event::Text(text) => {
                let numbers = Page::buttons_in(&text).map(|(_, number)| number);
                acts.extend(numbers.map(|number| page.buttons[number].link.clone()));
            }
            _ => {}
        }
    }
    acts
}

/// Its words as the component draws them, with those of the buttons.
fn says(page: &Page) -> String {
    let words: Vec<_> = Rendered::new(&source(page))
        .texts()
        .map(str::to_owned)
        .collect();
    let words = words.join("\n");
    let mut said = String::new();
    let mut from = 0;
    for (at, number) in Page::buttons_in(&words) {
        said.push_str(&words[from..at.start]);
        said.push_str(&page.buttons[number].label);
        from = at.end;
    }
    said + &words[from..]
}

fn name(tone: Tone) -> &'static str {
    match tone {
        Tone::Good => "good",
        Tone::Warn => "warn",
        Tone::Bad => "bad",
        Tone::Busy => "busy",
        Tone::Quiet => "quiet",
    }
}

#[test]
fn only_what_a_creator_wrote_out_itself_acts() {
    let cases = include_str!("../../../../../../blood/client/paper/acts.json");
    let cases: Vec<Case> = serde_json::from_str(cases).unwrap();
    for case in cases {
        let page = Page::own(&case.text, case.you.as_deref());
        assert_eq!(acting(&page), case.acts, "{}", case.text);
        assert_eq!(tones(&page), case.tones, "{}", case.text);
        if let Some(words) = case.says {
            assert_eq!(says(&page), words, "{}", case.text);
        }
        let page = Page::of_others(&case.text);
        assert!(acting(&page).is_empty() && tones(&page).is_empty());
        assert!(page.buttons.is_empty(), "{}", case.text);
    }
}

#[test]
fn a_button_says_what_it_calls_and_a_way_where_it_leads() {
    let args = [("task", "3"), ("why", "a b")];
    let args = args.map(|(name, value)| (name.to_owned(), value.to_owned()));
    let take = Goal::Do {
        method: "take".to_owned(),
        args: args.into(),
    };
    assert_eq!(goal_of("phux:do/take?task=3&why=a%20b"), Some(take));
    let block = |computer: Option<&str>| Goal::Block {
        computer: computer.map(str::to_owned),
        number: 7,
    };
    assert_eq!(goal_of("phux://pane/@7"), Some(block(None)));
    assert_eq!(goal_of("phux://pane/box/@7"), Some(block(Some("box"))));
}

#[test]
fn a_word_has_the_colour_of_its_meaning() {
    let page = Page::own("a [**very** bad](phux:as/bad) b", None);
    let text = written(&page)[0];
    let (at, _) = &text.tones[0];
    assert_eq!(&text.source[at.clone()], "**very** bad");
}

#[test]
fn what_nobody_would_see_is_shown() {
    let shown = visible("a\u{202e}b\u{200b}\u{1b}[31m");
    assert_eq!(shown, "a\u{fffd}b\u{fffd}\u{fffd}[31m");
    assert_eq!(visible("👩\u{200d}🚀\tZoë\n"), "👩\u{200d}🚀\tZoë\n");
    let of_others = Page::of_others("a&#x202e;b *c*");
    assert_eq!(says(&of_others), "a\u{fffd}b c");
    let formula = Page::of_others("\\[a\\] $b$\n\n    $c\n");
    assert_eq!(says(&formula), "[a] $b$\n$c");
}

/// What acts by the rule itself, without anything being made of the text.
fn by_rule(source: &str) -> Vec<String> {
    let (mut closed, mut acts) = (0, Vec::new());
    for (event, _) in events(source) {
        match event {
            Event::Start(Tag::BlockQuote(_) | Tag::Image { .. }) => closed += 1,
            Event::End(TagEnd::BlockQuote(_) | TagEnd::Image) => closed -= 1,
            Event::Start(Tag::Link {
                link_type: LinkType::Inline,
                dest_url,
                ..
            }) if closed == 0 && goal_of(&dest_url).is_some() => {
                acts.push(dest_url.to_string());
            }
            _ => {}
        }
    }
    acts
}

#[test]
fn nothing_acts_in_random_text_that_the_rule_does_not_name() {
    let parts = [
        "[Go](phux:do/go)",
        "[@2](phux://pane/@2)",
        "[x](phux:as/bad)",
        "[Pat](phux:who/owner)",
        "[a][b]",
        "[b]",
        "[b]: phux:do/drop\n",
        "> ",
        "- ",
        "1. ",
        "\n",
        "\n\n",
        "| a |\n|---|\n| ",
        " |",
        "`",
        "```\n",
        "*",
        "**",
        "_",
        "~~",
        "$",
        "\\",
        "\\(",
        "\\)",
        "\\[",
        "\\]",
        "[",
        "]",
        "(",
        ")",
        "!",
        "<",
        ">",
        "<b>",
        "</b>",
        "# ",
        "    ",
        "a",
        "word ",
        "&#91;",
        "&#93;",
        "&#x202e;",
        "&",
        "www.a.b/",
        "https://a.b/",
        "<phux:do/drop>",
        "![p](phux:do/drop)",
        "\r",
        "\t",
        "=",
        "---\n",
        "é",
        "$$\n",
    ];
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut wrong = Vec::new();
    for _ in 0..20_000 {
        let mut text = String::new();
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            usize::try_from(seed >> 33).unwrap()
        };
        for _ in 0..=(next() % 9) {
            text.push_str(parts[next() % parts.len()]);
        }
        let read = visible(&text.replace("\r\n", "\n").replace('\r', " "));
        assert!(acting(&Page::of_others(&text)).is_empty(), "{text:?}");
        let page = Page::own(&text, Some("owner"));
        let (is, must) = (acting(&page), by_rule(&read));
        let mut named = must.iter();
        if !is.iter().all(|one| named.any(|named| named == one)) {
            wrong.push((text, is, must));
        }
    }
    let shortest = wrong.iter().min_by_key(|one| one.0.len());
    assert_eq!(shortest, None);
}
