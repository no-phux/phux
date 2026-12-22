//! The words people and programs name a block with.

use bytes::{Bytes, BytesMut};
use phux_protocol::v2::words::{Phrase, Place, PlaceArgs, PlaceWord, Target, WORDS, WordsError};
use phux_protocol::v2::{FromClient, Side, ToServer};
use proptest::prelude::*;
use serde_json::json;

fn target(said: &str) -> Target {
    said.parse().unwrap_or_else(|e| panic!("{said}: {e}"))
}

fn phrase(said: &str, of: Option<&str>) -> Phrase {
    Phrase::read(said, of).unwrap()
}

fn refused(said: &str) -> WordsError {
    said.parse::<Target>().expect_err(said)
}

/// One place as each kind of client says it.
struct Sentence {
    typed: Vec<(PlaceWord, Option<&'static str>)>,
    typed_of: Option<&'static str>,
    tool: serde_json::Value,
    means: Place,
    answer: &'static str,
}

#[test]
fn every_sentence_means_the_same_everywhere() {
    let side = PlaceWord::Side;
    let sentences = [
        // phux open claude --right
        Sentence {
            typed: vec![(side(Side::Right), None)],
            typed_of: None,
            tool: json!({"right_of": "self"}),
            means: Place::Beside(Side::Right, Target::Asker.into()),
            answer: "right of self",
        },
        // phux open shell --below right
        Sentence {
            typed: vec![(side(Side::Below), Some("right"))],
            typed_of: None,
            tool: json!({"below": "right"}),
            means: Place::Beside(Side::Below, Target::Beside(Side::Right).into()),
            answer: "below right",
        },
        // phux open shell --left --of @7
        Sentence {
            typed: vec![(side(Side::Left), None)],
            typed_of: Some("@7"),
            tool: json!({"left_of": "@7"}),
            means: Place::Beside(Side::Left, target("@7").into()),
            answer: "left of @7",
        },
        // phux open shell --above right --of %tests
        Sentence {
            typed: vec![(side(Side::Above), Some("right"))],
            typed_of: Some("%tests"),
            tool: json!({"above": "right", "of": "%tests"}),
            means: Place::Beside(Side::Above, phrase("right", Some("%tests"))),
            answer: "above right of %tests",
        },
        Sentence {
            typed: vec![(PlaceWord::Stack, Some("studio/^3fga2c"))],
            typed_of: None,
            tool: json!({"stack_with": "studio/^3fga2c"}),
            means: Place::Stack(target("studio/^3fga2c").into()),
            answer: "in a stack with studio/^3fga2c",
        },
        Sentence {
            typed: vec![(PlaceWord::Tab, None)],
            typed_of: None,
            tool: json!({"new_tab": true}),
            means: Place::NewTab,
            answer: "in a new tab",
        },
        Sentence {
            typed: vec![(PlaceWord::Detached, None)],
            typed_of: None,
            tool: json!({"detached": true}),
            means: Place::Detached,
            answer: "in no tab",
        },
    ];
    for sentence in sentences {
        let typed = Place::read(sentence.typed, sentence.typed_of).unwrap();
        let tool: PlaceArgs = serde_json::from_value(sentence.tool).unwrap();
        assert_eq!(typed.as_ref(), Some(&sentence.means));
        assert_eq!(tool.read().unwrap(), typed);
        assert_eq!(sentence.means.to_string(), sentence.answer);
        // And the server reads what a client says about the block.
        if let Some(near) = sentence.means.near() {
            assert_eq!(asked_of_a_server(near), *near);
        }
    }
    assert_eq!(Place::read([], None), Ok(None));
    assert_eq!(PlaceArgs::default().read(), Ok(None));
}

/// A phrase as `RESOLVE` carries its words, read at the other end.
fn asked_of_a_server(phrase: &Phrase) -> Phrase {
    let message = FromClient::Resolve(phux_protocol::v2::client::Resolve {
        request_id: 1,
        caller: None,
        words: phrase.target.to_string(),
        of: None,
        asked_by: None,
    });
    let mut out = BytesMut::new();
    message.encode(&mut out).unwrap();
    let read = ToServer::decode(&Bytes::from(out)).unwrap();
    let ToServer::Client(FromClient::Resolve(read)) = read else {
        panic!("{read:?}");
    };
    let of = phrase.of.as_ref().map(ToString::to_string);
    Phrase::read(&read.words, of.as_deref()).unwrap()
}

#[test]
fn every_form_is_read_and_written_the_same() {
    let forms = [
        "self",
        "starter",
        "left",
        "right",
        "above",
        "below",
        "@0",
        "@7",
        "@4294967295",
        "studio/@7",
        "^3fga2c",
        "^abcdefghijklmnopqrstuvwxyz",
        "a/b/^3fga2c",
        "%tests",
        "%Code Review",
        "%a:b",
        "%fix/#12",
        "studio/%tests",
        "@odd/@7",
        "#build",
        "work",
        "feature/login",
        "work:logs",
        "work:v1.2",
        "work:a:b",
        "my work",
        "Right",
        "parent",
    ];
    for form in forms {
        assert_eq!(target(form).to_string(), form);
    }
    // A key is read in either case, and written in one.
    assert_eq!(target("^3FGA2C").to_string(), "^3fga2c");
    // Six words are no names. Anything else is one, and stays one.
    for word in WORDS {
        assert!(!matches!(target(word), Target::Named(_)), "{word}");
    }
    for name in ["Right", "up", "parent", "feature/left"] {
        assert!(matches!(target(name), Target::Named(_)), "{name}");
    }
    // A mark after a slash means another host, whatever that is called.
    let Target::Number(Some(host), number) = target("a/%b/@7") else {
        panic!();
    };
    assert_eq!((host.as_str(), number.0), ("a/%b", 7));
}

#[test]
fn what_changed_its_meaning_is_refused_and_says_what_to_write() {
    let says = |said: &str| {
        let refused = refused(said);
        (refused.reason(), refused.to_string())
    };
    for (said, instead) in [
        (".", "`self`"),
        ("=", "name a block"),
        ("work:1", "`work:logs`"),
        ("work:1.0", "`^3fga2c`"),
        ("work:2024", "`^3fga2c`"),
    ] {
        let (reason, message) = says(said);
        assert_eq!(reason, "retired_target", "{said}");
        assert!(message.contains(instead), "{message}");
    }
    assert_eq!(says("").0, "no_target");
    for said in [
        "@",
        "@x",
        "@-1",
        "@+1",
        "@4294967296",
        "^",
        "^3fga2",
        "^3f9a2c",
        "^3fga2c!",
        "%",
        "#",
        "% ",
        "/@7",
        " ",
        "work:",
        ":logs",
        "a\nb",
        "studio/#build",
        "studio/%",
    ] {
        assert_eq!(says(said).0, "invalid_target", "{said:?}");
        // Nothing said back can move a terminal's cursor.
        assert!(!says(said).1.contains('\n'));
    }
    let long = "x".repeat(257);
    assert!(long.parse::<Target>().is_err() && long[1..].parse::<Target>().is_ok());
}

#[test]
fn a_place_is_said_once_and_near_one_block() {
    use PlaceWord::{Detached, Side as On, Stack, Tab};
    let read = |said: &[(PlaceWord, Option<&'static str>)], of| {
        Place::read(said.iter().copied(), of).unwrap_err()
    };
    let right = On(Side::Right);
    let two = read(&[(right, None), (Tab, None)], None);
    assert_eq!(two, WordsError::TwoPlaces(right, Tab));
    assert_eq!(two.to_string(), "say one place, not both `right` and `tab`");
    let alone = read(&[(Tab, Some("work"))], None);
    assert_eq!(alone, WordsError::PlaceAlone(Tab, "work".to_owned()));
    let alone = read(&[(Detached, None)], Some("@7"));
    assert_eq!(alone, WordsError::PlaceAlone(Detached, "@7".to_owned()));
    assert_eq!(read(&[], Some("@7")), WordsError::OnlyStart);
    // `of` is where a side starts, and a block has no start.
    let start = read(&[(right, Some("@3"))], Some("@7"));
    assert_eq!(start, WordsError::NoStart(target("@3")));
    for (near, of) in [("#build", None), ("work:logs", None)] {
        let refused = read(&[(Stack, Some(near))], of);
        assert_eq!(refused.reason(), "not_one_block", "{near}");
    }
    assert_eq!(
        read(&[(Stack, None)], Some("#build")).reason(),
        "not_one_block"
    );
    // A tool that says something else as well is told, not half obeyed.
    let more = json!({"right_of": "self", "ratio": 0.5});
    assert!(serde_json::from_value::<PlaceArgs>(more).is_err());
}

#[test]
fn words_about_the_asker_are_known_before_anything_is_sent() {
    for (said, of, about) in [
        ("self", None, true),
        ("starter", None, true),
        ("right", None, true),
        ("right", Some("@7"), false),
        ("right", Some("self"), true),
        ("right", Some("left"), true),
        ("@7", None, false),
        ("work", None, false),
        ("%self", None, false),
    ] {
        assert_eq!(
            phrase(said, of).is_about_the_asker(),
            about,
            "{said} {of:?}"
        );
    }
}

proptest! {
    /// Nothing anyone types stops the reader, and what it takes means the
    /// same when it is written and read again.
    #[test]
    fn words_that_are_read_mean_the_same_when_written(
        said in "[a-z:./@^%# 0-9\u{e9}\n-]{0,12}",
    ) {
        if let Ok(target) = said.parse::<Target>() {
            prop_assert_eq!(target.to_string().parse::<Target>(), Ok(target));
        }
    }
}
