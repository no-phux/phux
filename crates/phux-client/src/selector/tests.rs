/// Every canonical form prints back as written, so a miss can name it.
#[test]
fn display_round_trips_through_parse() {
    for raw in [
        ".",
        "work",
        "work:2",
        "work:logs",
        "work:2.1",
        "work:logs.0",
        "@7",
        "build-box/@3",
        "#ci",
        "%claude",
    ] {
        let selector = super::parse(raw).expect(raw);
        assert_eq!(selector.to_string(), raw);
    }
}

/// Links name what the plain text names, however a program escaped them.
#[test]
fn a_link_is_the_target_in_it() {
    for (link, text) in [
        ("phux://pane/@7", "@7"),
        ("phux://pane/%407/", "@7"),
        ("phux://pane/build-box/@3", "build-box/@3"),
        ("phux://session/work", "work"),
        ("phux://session/my%20work:2.1", "my work:2.1"),
        ("phux://tab/work/1", "work:0"),
    ] {
        assert_eq!(super::parse(link), super::parse(text), "{link}");
    }
    for bad in [
        "phux://",
        "phux://pane",
        "phux://pane/work",
        "phux://session/@7",
        "phux://session/%23tag",
        "phux://session/phux://pane/@7",
        "phux://tab/work/0",
        "phux://tab/work",
        "phux://folder/tmp",
        "phux://pane/%4",
        "phux://session/a%0Ab",
        "phux://session/a%1B]0;x%07",
        "phux://session/a%E2%80%AEb",
    ] {
        assert_eq!(super::parse(bad), Err(ParseError::BadLink(bad.to_owned())));
    }
}

use super::*;

/// The session-name rule (`rename::check_session_name`) is exactly "the
/// selector parses back to this session": names it accepts round-trip,
/// and every non-blank name it refuses parses as something else.
#[test]
fn session_name_rule_matches_the_selector_grammar() {
    let names = [
        "work",
        ".config",
        "a.b",
        "a/b",
        "a b",
        "x@y",
        "a=b",
        "w-2",
        ".",
        "=",
        "@3",
        "@x",
        "#tag",
        "#",
        "%agent",
        "%",
        "x:y",
        ":",
        "a:1.2",
        "devbox/@7",
        "/@1",
        "^abcdef",
        "^",
    ];
    for name in names {
        let addressable =
            matches!(parse(name), Ok(Selector::Session(ref parsed)) if parsed == name);
        assert_eq!(
            crate::rename::check_session_name(name).is_ok(),
            addressable,
            "{name:?}"
        );
    }
}

#[test]
fn an_explicit_id_is_taken_as_given() {
    assert_eq!(
        parse("@9").unwrap().explicit_id(),
        Some(ResourceId::local(9))
    );
    assert_eq!(
        parse("edge/@4").unwrap().explicit_id(),
        Some(ResourceId::satellite("edge", 4))
    );
    assert_eq!(parse("work").unwrap().explicit_id(), None);
}

#[test]
fn parse_accepts_every_form() {
    let session = |s: &str| s.to_owned();
    for (raw, expected) in [
        (".", Selector::Current),
        ("work", Selector::Session(session("work"))),
        (
            "work:1",
            Selector::Group(session("work"), GroupRef::Index(1)),
        ),
        (
            "work:editor",
            Selector::Group(session("work"), GroupRef::Tag(session("editor"))),
        ),
        (
            "work:1.2",
            Selector::Pane(session("work"), GroupRef::Index(1), 2),
        ),
        ("@42", Selector::ResourceId(42)),
        (
            "devbox/@42",
            Selector::SatelliteResourceId {
                host: session("devbox"),
                id: 42,
            },
        ),
        (
            "/@1",
            Selector::SatelliteResourceId {
                host: String::new(),
                id: 1,
            },
        ),
        ("#build", Selector::Tag(session("build"))),
        ("%build", Selector::Agent(session("build"))),
        ("%r2-d2_9", Selector::Agent(session("r2-d2_9"))),
        ("^AB23cd", Selector::Key(session("ab23cd"))),
    ] {
        assert_eq!(parse(raw).unwrap(), expected, "{raw}");
    }
}

#[test]
fn parse_rejects_malformed_selectors() {
    assert_eq!(parse(""), Err(ParseError::Empty));
    assert!(matches!(parse("@nope"), Err(ParseError::BadResourceId(_))));
    assert!(matches!(
        parse("devbox/@nope"),
        Err(ParseError::BadResourceId(_))
    ));
    assert!(matches!(
        parse("work:1.x"),
        Err(ParseError::BadPaneIndex(_))
    ));
    assert_eq!(parse("#"), Err(ParseError::EmptyTag));
    assert_eq!(parse("="), Err(ParseError::LastUnsupported));
    assert_eq!(parse("%"), Err(ParseError::EmptyAgentName));
    for bad in ["^", "^abc", "^ab1cde", &"a".repeat(30)] {
        let raw = if bad.starts_with('^') {
            bad.to_owned()
        } else {
            format!("^{bad}")
        };
        assert!(
            matches!(parse(&raw), Err(ParseError::BadKeyPrefix(_))),
            "{raw}"
        );
    }
    // Hub-local: `%a/@1` is a bad agent name, never a satellite id.
    let longest = "a".repeat(AGENT_NAME_MAX_LEN);
    assert_eq!(
        parse(&format!("%{longest}")).unwrap(),
        Selector::Agent(longest.clone())
    );
    for bad in [
        "%a/@1".to_owned(),
        "%Build".to_owned(),
        "%9lives".to_owned(),
        "%-lead".to_owned(),
        "%_lead".to_owned(),
        "%my agent".to_owned(),
        "%añejo".to_owned(),
        format!("%{longest}a"),
    ] {
        assert!(
            matches!(parse(&bad), Err(ParseError::BadAgentName(_))),
            "{bad}"
        );
    }
    assert!(is_addressable_agent_name("build"));
    assert!(!is_addressable_agent_name("Build Runner"));
    assert!(!is_addressable_agent_name(""));
}
