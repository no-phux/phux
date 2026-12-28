use rune_kit::markdown::Rendered;
use serde::Deserialize;

use super::{MARK, Page, events, visible};
use crate::two::paper::goal::{Goal, Tone, goal_of};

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

/// What acts in it, in the order in which it stands there.
fn acting(page: &Page) -> Vec<String> {
    let mut acts = Vec::new();
    for (event, _) in events(&page.source) {
        match event {
            rune_markdown::Event::Start(rune_markdown::Tag::Link { dest_url, .. }) => {
                let way = dest_url.strip_prefix(&format!("{}:", *MARK));
                acts.extend(way.map(str::to_owned));
            }
            rune_markdown::Event::Text(text) => {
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
    let words: Vec<_> = Rendered::new(&page.source)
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
        let tones: Vec<_> = page.tones.iter().map(|(_, tone)| name(*tone)).collect();
        assert_eq!(tones, case.tones, "{}", case.text);
        if let Some(words) = case.says {
            assert_eq!(says(&page), words, "{}", case.text);
        }
        let page = Page::of_others(&case.text);
        assert!(acting(&page).is_empty() && page.tones.is_empty());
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
    let [(at, _)] = &page.tones[..] else {
        panic!("{page:?}")
    };
    assert_eq!(&page.source[at.clone()], "**very** bad");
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
