use phux_protocol::v2::talk::Entry;

use super::*;
use crate::Tested;

const ID: &str = "msg_1/text/0";

fn began() -> What {
    What::Began {
        id: ID.to_owned(),
        role: Role::Assistant,
    }
}

fn more(text: &str) -> What {
    What::More {
        id: ID.to_owned(),
        text: text.to_owned(),
    }
}

fn ended(text: &str) -> What {
    What::Ended {
        id: ID.to_owned(),
        role: Role::Assistant,
        text: text.to_owned(),
    }
}

/// What a session shows that was read with `read` in it, after `what`.
fn after(read: Option<Entry>, what: impl IntoIterator<Item = What>) -> Option<Entry> {
    let mut picture = Picture::default();
    picture.begin(read.into_iter().collect(), false);
    let mut parts = Parts::default();
    for what in what {
        parts.hear(&mut picture, what);
    }
    picture.get(ID).cloned()
}

fn text(read: Option<&str>, what: impl IntoIterator<Item = What>) -> Option<String> {
    let read = read.map(|text| said(ID, Role::Assistant, text, false));
    after(read, what).map(|entry| entry.text)
}

#[test]
fn a_text_grows_and_ends() -> Tested {
    assert_eq!(text(None, [began(), more("\n")]), None);
    let all = [began(), more("\n"), more("a\x1b["), more("1mb")];
    assert_eq!(text(None, all).as_deref(), Some("\nab"));
    let all = [began(), more("a"), ended("whole")];
    let entry = after(None, all).ok_or("nothing")?;
    assert_eq!((entry.text.as_str(), entry.is_final), ("whole", true));
    assert_eq!(after(None, [began(), ended(" \n")]), None);
    Ok(())
}

/// It was read in the middle, and the stream held pieces of before and after.
#[test]
fn a_text_that_was_read_is_not_doubled() {
    let read = Some("one two three");
    let pieces = || [more(" two"), more(" three")];
    assert_eq!(text(read, pieces()).as_deref(), read);
    let more_of_it = pieces().into_iter().chain([more(" four"), more(" five")]);
    assert_eq!(
        text(read, more_of_it).as_deref(),
        Some("one two three four five")
    );
    // It began in the stream too.
    let all = [began(), more("one two"), more(" three"), more(" four")];
    assert_eq!(text(read, all).as_deref(), Some("one two three four"));
    // Nothing of it was in what was read.
    assert_eq!(
        text(read, [more(" four")]).as_deref(),
        Some("one two three four")
    );
    assert_eq!(text(Some(""), [more("one")]).as_deref(), Some("one"));
    // The end is always right.
    let entry = said(ID, Role::Assistant, "wrong", false);
    assert_eq!(
        after(Some(entry), [ended("right")]),
        Some(said(ID, Role::Assistant, "right", true))
    );
}

#[test]
fn what_is_over_or_left_out_stays_so() {
    let over = said(ID, Role::Assistant, "over", true);
    let late = [began(), more("late")];
    assert_eq!(after(Some(over.clone()), late), Some(over));
    assert_eq!(after(None, [more("late"), ended("late")]), None);
}

/// A step that did not work is tried again under the same name.
#[test]
fn a_text_may_begin_again() {
    let all = [began(), more("first"), began(), more("second")];
    assert_eq!(text(None, all).as_deref(), Some("second"));
}

#[test]
fn a_tool_is_used() -> Tested {
    let id = || ID.to_owned();
    let tool = || What::Tool {
        id: id(),
        name: "shell".to_owned(),
    };
    let called = || What::Called {
        id: id(),
        summary: "ls".to_owned(),
    };
    let gave = |output: &str| What::Gave {
        id: id(),
        status: ToolStatus::Ok,
        output: output.to_owned(),
    };
    let entry = after(None, [tool(), called()]).ok_or("nothing")?;
    assert!(!entry.is_final && entry.text.is_empty());
    let all = [
        tool(),
        called(),
        gave("\x1b[1ma"),
        gave("again"),
        called(),
        tool(),
    ];
    let entry = after(None, all).ok_or("nothing")?;
    assert!(entry.is_final);
    let used = entry.tool.ok_or("no tool")?;
    assert_eq!(used.status, ToolStatus::Ok);
    assert_eq!((used.name.as_str(), used.summary.as_str()), ("shell", "ls"));
    assert_eq!(used.output, "a");
    assert_eq!(
        after(None, [called(), gave("of one that was left out")]),
        None
    );
    Ok(())
}
