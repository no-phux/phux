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
    typed: &'static str,
    tool: serde_json::Value,
    means: Place,
    answer: &'static str,
}

#[test]
fn every_sentence_means_the_same_everywhere() {
    let sentences = [
        // phux open claude --right
        Sentence {
            typed: "--right",
            tool: json!({"right_of": "self"}),
            means: Place::Beside(Side::Right, Target::Asker.into()),
            answer: "right of self",
        },
        // phux open shell --below right
        Sentence {
            typed: "--below right",
            tool: json!({"below": "right"}),
            means: Place::Beside(Side::Below, Target::Beside(Side::Right).into()),
            answer: "below right",
        },
        // phux open shell --left --of @7
        Sentence {
            typed: "--left --of @7",
            tool: json!({"left_of": "@7"}),
            means: Place::Beside(Side::Left, target("@7").into()),
            answer: "left of @7",
        },
        // phux open shell --above right --of %tests
        Sentence {
            typed: "--above right --of %tests",
            tool: json!({"above": "right", "of": "%tests"}),
            means: Place::Beside(Side::Above, phrase("right", Some("%tests"))),
            answer: "above right of %tests",
        },
        Sentence {
            typed: "--stack studio/^3fga2c",
            tool: json!({"stack_with": "studio/^3fga2c"}),
            means: Place::Stack(target("studio/^3fga2c").into()),
            answer: "in a stack with studio/^3fga2c",
        },
        Sentence {
            typed: "--tab",
            tool: json!({"new_tab": true}),
            means: Place::NewTab,
            answer: "in a new tab",
        },
        Sentence {
            typed: "--detached",
            tool: json!({"detached": true}),
            means: Place::Detached,
            answer: "in no tab",
        },
    ];
    for sentence in sentences {
        let args = sentence.typed.split(' ');
        let (typed, rest) = Place::take(args).unwrap();
        assert_eq!((typed.as_ref(), rest), (Some(&sentence.means), vec![]));
        let mut tool = sentence.tool.as_object().unwrap().clone();
        assert_eq!(PlaceArgs::take(&mut tool).unwrap(), typed);
        assert!(tool.is_empty());
        assert_eq!(sentence.means.to_string(), sentence.answer);
        // And the server reads what a client says about the block.
        if let Some(near) = sentence.means.near() {
            assert_eq!(asked_of_a_server(near), *near);
        }
    }
    assert_eq!(Place::read([], None), Ok(None));
    assert_eq!(PlaceArgs::take(&mut serde_json::Map::new()), Ok(None));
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
    for name in ["up", "parent", "feature/left", "right-hand", "self test"] {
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
    // Where a side starts is one block too.
    assert_eq!(
        read(&[(right, Some("left"))], Some("#build")).reason(),
        "not_one_block"
    );
    assert_eq!(
        read(&[(right, Some("left"))], Some("a:b")).reason(),
        "not_one_block"
    );
}

#[test]
fn a_name_after_a_side_is_the_thing_to_open() {
    let take = |typed: &'static str| {
        let (place, rest) = Place::take(typed.split(' ')).unwrap();
        (place.unwrap().to_string(), rest)
    };
    assert_eq!(
        take("--right claude"),
        ("right of self".to_owned(), vec!["claude"])
    );
    assert_eq!(
        take("claude --right"),
        ("right of self".to_owned(), vec!["claude"])
    );
    let (place, rest) = take("--right shell htop");
    assert_eq!((&*place, rest), ("right of self", vec!["shell", "htop"]));
    for (typed, place) in [
        ("--below right shell", "below right"),
        ("--right self shell", "right of self"),
        ("--left @7 shell", "left of @7"),
        (
            "--stack studio/%tests shell",
            "in a stack with studio/%tests",
        ),
        ("shell --right --of @7", "right of @7"),
        // Said outright, a name is a block.
        ("--right=work shell", "right of work"),
        ("--right-of work shell", "right of work"),
        ("--of work --right shell", "right of work"),
    ] {
        assert_eq!(take(typed), (place.to_owned(), vec!["shell"]), "{typed}");
    }
    // What is to be run is nobody's place, and other arguments stay.
    let (place, rest) = take("--name x --right shell -- ls --left --of");
    assert_eq!(place, "right of self");
    assert_eq!(rest.join(" "), "--name x shell -- ls --left --of");
    let refused = |typed: &'static str| Place::take(typed.split(' ')).unwrap_err();
    assert_eq!(refused("shell --of"), WordsError::NoBlock("--of"));
    assert_eq!(
        refused("--right --of @7 --of @9").to_string(),
        "say once where to start, not both `@7` and `@9`"
    );
    // Another argument is never a block, unless it is said outright.
    assert_eq!(
        refused("--right-of --name x"),
        WordsError::NoBlock("--right-of")
    );
    assert_eq!(refused("--of --right").reason(), "invalid_place");
    assert_eq!(take("--right-of=--x shell").0, "right of --x");
    assert_eq!(refused("--right --left shell").reason(), "invalid_place");
    assert_eq!(refused("--tab=work shell").reason(), "invalid_place");
    assert_eq!(refused("--right @x shell").reason(), "invalid_target");
}

#[test]
fn a_misspelled_place_is_refused_and_never_no_place() {
    let take = |args: serde_json::Value| {
        let mut args = args.as_object().unwrap().clone();
        let place = PlaceArgs::take(&mut args);
        (place, args)
    };
    for (said, write) in [
        ("right", "right_of"),
        ("rightOf", ""),
        ("right-of", "right_of"),
        ("Right_Of", "right_of"),
        ("above_of", "above"),
        ("stack", "stack_with"),
        ("newtab", ""),
        ("tab", "new_tab"),
    ] {
        let (place, left) = take(json!({"flavor": "claude", said: "self"}));
        if write.is_empty() {
            // Nothing this knows, so it is left, and the tool refuses it.
            assert_eq!((place, left.contains_key(said)), (Ok(None), true), "{said}");
        } else {
            let refused = WordsError::Argument(said.to_owned(), write);
            assert_eq!(place, Err(refused), "{said}");
        }
    }
    // The tool's own arguments are what is left.
    let (place, left) = take(json!({"flavor": "claude", "right_of": "self", "of": null}));
    assert_eq!(place.unwrap().unwrap().to_string(), "right of self");
    assert_eq!(serde_json::Value::Object(left), json!({"flavor": "claude"}));
    let kind = |args| take(args).0.unwrap_err().to_string();
    assert_eq!(
        kind(json!({"right_of": 7})),
        "`right_of` takes text that names a block"
    );
    assert_eq!(
        kind(json!({"new_tab": "yes"})),
        "`new_tab` takes true or false"
    );
    assert_eq!(take(json!({"new_tab": false})).0, Ok(None));
    let schema = serde_json::to_value(schemars::schema_for!(PlaceArgs)).unwrap();
    assert_eq!(schema["additionalProperties"], json!(false));
}

#[test]
fn what_is_nearly_a_word_is_not_taken_for_a_name() {
    for (said, write) in [("Right", "right"), ("right ", "right"), (" SELF", "self")] {
        let refused = refused(said);
        assert_eq!(refused, WordsError::Nearly(said.to_owned(), write));
        assert!(refused.to_string().contains(&format!("written `{write}`")));
    }
    // What phux itself answers with.
    for said in [
        "right of self",
        "left of @7",
        "above self",
        "below right of %tests",
    ] {
        assert!(matches!(refused(said), WordsError::Answer(_)), "{said}");
    }
    let hint = |said: &str| target(said).hint();
    assert!(hint("parent").unwrap().contains("`starter`"));
    assert!(hint(&"a2".repeat(13)).unwrap().contains("`^`"));
    assert_eq!(hint(&"a1".repeat(13)), None);
    assert!(hint("work:logs.0").unwrap().contains("not counted"));
    for said in ["work", "work:logs", "work:v1.x", "work:logs.", "@7"] {
        assert_eq!(hint(said), None, "{said}");
    }
}

#[test]
fn a_refusal_is_short_and_can_be_printed() {
    let long = "x".repeat(5_000_000);
    let bad = [
        format!("@{long}"),
        format!("^{long}\u{1b}[2J"),
        format!("%{long}"),
        format!("a/#{long}\u{7}"),
        "@\u{1b}[2J".to_owned(),
        "^\u{1b}]0;x\u{7}".to_owned(),
        "a\u{1b}/#b".to_owned(),
        format!("work:{}", "1".repeat(5_000_000)),
        format!("right of self\n{long}"),
    ];
    let place = |given: &str| {
        let said = [(PlaceWord::Tab, Some(given))];
        Place::read(said, None).unwrap_err()
    };
    let refused = bad.iter().map(|said| said.parse::<Target>().unwrap_err());
    for refused in refused.chain(bad.iter().map(|said| place(said))) {
        let text = refused.to_string();
        assert!(text.len() < 400, "{} bytes", text.len());
        assert!(!text.contains(char::is_control), "{text:?}");
    }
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
