//! What `talk/1` looks like and what each change does. The clients in Blood
//! are held to the same `talk.json`.

use phux_protocol::v2::agent::{About, Detail};
use phux_protocol::v2::talk::{
    Chunk, Cut, Offer, Phase, STOP, State, Stop, Stopped, TELL, Tell, Told,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

fn written(name: &str) -> Value {
    let all: Value = serde_json::from_str(include_str!("talk.json")).unwrap();
    let found = all.pointer(name);
    found.unwrap_or_else(|| panic!("no {name}")).clone()
}

/// It is read, and written the same way again.
fn read<T: Serialize + DeserializeOwned>(name: &str) -> T {
    let text = written(name);
    let read: T = serde_json::from_value(text.clone()).unwrap();
    assert_eq!(serde_json::to_value(&read).unwrap(), text, "{name}");
    read
}

#[test]
fn changes_make_the_next_cut_of_the_last() {
    let mut cut: Cut = read("/cut");
    for number in 0..3 {
        let chunk: Chunk = read(&format!("/chunks/{number}"));
        for change in chunk.changes {
            cut.take(change);
        }
    }
    assert_eq!(serde_json::to_value(cut).unwrap(), written("/after"));
}

#[test]
fn nothing_was_heard_at_first() {
    assert_eq!(read::<Cut>("/joining"), Cut::default());
    let refused: Cut = read("/refused");
    assert_eq!(refused.state.phase, Phase::Refused);
}

#[test]
fn what_is_left_out_is_empty_and_what_is_unknown_is_skipped() {
    let short: Cut = serde_json::from_value(written("/short")).unwrap();
    assert_eq!(short, read("/short_means"));
}

#[test]
fn both_methods_name_the_block() {
    let tell: Tell = read("/tell");
    let stop: Stop = read("/stop");
    assert_eq!(tell.pane, stop.pane);
    assert_eq!(tell.pane.as_bytes(), &[1; 16]);
    read::<Told>("/told");
    assert!(read::<Stopped>("/stopped").stopped);
}

#[test]
fn a_session_says_whether_it_can_be_talked_with() {
    assert_eq!(read::<Detail>("/details/terminal_only").talk, None);
    let talks: Detail = read("/details/talks");
    assert_eq!(talks.talk, Some(Offer::default()));
    assert!(Offer::default().has(TELL) && Offer::default().has(STOP));
    let reads = read::<Detail>("/details/reads_only").talk.unwrap();
    assert!(reads.why.is_none() && !reads.has(TELL) && !reads.has(STOP));
    let why = read::<Detail>("/details/says_why").talk.unwrap().why;
    assert!(why.is_some());
}

#[test]
fn a_conversation_that_begins_has_its_id_only_then() {
    let Detail { mut about, .. } = read("/details/begins");
    assert_eq!((about.check(), &about.native_id), (Ok(()), &None));
    about.begins();
    assert_eq!(about.native_id.as_deref(), Some("ses_2"));
    assert_eq!(about.fresh, None);
    let begun = about.clone();
    about.begins();
    assert_eq!(about, begun);
}

#[test]
fn what_is_to_begin_is_checked() {
    let about = written("/details/begins");
    let refused = |path: &str, value: Value| {
        let mut about = about.clone();
        *about.pointer_mut(path).unwrap() = value;
        serde_json::from_value::<About>(about).unwrap().check()
    };
    for name in ["id", "agent", "model/provider", "model/id", "model/variant"] {
        for text in [" ".to_owned(), "x".repeat(257)] {
            let why = refused(&format!("/fresh/{name}"), text.into()).unwrap_err();
            assert!(why.contains("name"), "{name}: {why}");
        }
    }
    for directory in ["work".to_owned(), format!("/{}", "x".repeat(4096))] {
        let why = refused("/fresh/directory", directory.into()).unwrap_err();
        assert!(why.contains("directory"), "{why}");
    }
    assert!(refused("/provider", " ".into()).is_err());
    let mut both = about;
    both["native_id"] = "ses_1".into();
    let both: About = serde_json::from_value(both).unwrap();
    assert!(both.check().is_err());
}

#[test]
fn what_was_said_is_not_printed() {
    let mut cut: Cut = read("/after");
    let chunk: Chunk = read("/chunks/0");
    let tell: Tell = read("/tell");
    cut.state = State::default();
    let printed = format!("{cut:?} {chunk:?} {tell:?}");
    for text in ["Where is it", "docs", "grep", "typo", "líne", "Go on"] {
        assert!(!printed.contains(text), "{printed}");
    }
}
