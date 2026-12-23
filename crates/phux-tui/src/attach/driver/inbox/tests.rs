use super::*;
use crate::render::Theme;
use phux_client::attach::input::StdinParser;
use phux_work::decision::{Capability, Provenance};
use ratatui::layout::Rect;

fn item(name: &str, payload: Payload, action: Action) -> Decision {
    Decision {
        id: name.into(),
        source: format!("build:{name}"),
        source_revision: 1,
        revision: 7,
        state: State::NeedsYou,
        title: format!("Review {name}"),
        payload,
        artifacts: vec![],
        urgency: 240,
        provenance: Provenance {
            host: "local".into(),
            harness: Some("Atlas".into()),
            ..Provenance::default()
        },
        actions: vec![Capability {
            action,
            needs: vec![],
            fails: vec![],
        }],
        created_at_ms: 0,
        updated_at_ms: 0,
        value: None,
    }
}

fn keys(inbox: &mut Inbox, text: &str) -> Option<Intent> {
    let mut parser = StdinParser::new();
    parser
        .feed(text.as_bytes())
        .into_iter()
        .chain(parser.flush())
        .find_map(|event| inbox.event(event))
}

fn screen(inbox: &Inbox) -> String {
    let buf = inbox.paint(Rect::new(0, 0, 96, 24), &Theme::default());
    buf.content
        .chunks(96)
        .map(|row| {
            row.iter()
                .map(ratatui::buffer::Cell::symbol)
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn focus_survives_reordering_and_filters_are_not_inbox_zero() {
    let mut view = Inbox::default();
    let hold = item(
        "one",
        Payload::Approval {
            approval_id: "gate".into(),
        },
        Action::Approve,
    );
    let patch = item(
        "two",
        Payload::Diff {
            artifact: "-old\n+new".into(),
        },
        Action::Apply,
    );
    view.replace(vec![hold.clone(), patch.clone()]);
    let frame = screen(&view);
    assert!(
        frame.contains("> |||| 240 [Atlas] [build:one]  Review one"),
        "{frame}"
    );
    assert!(frame.contains("Approval  gate"));
    assert!(matches!(
        keys(&mut view, "a"),
        Some(Intent::Act {
            action: Action::Approve,
            revision: 7,
            ..
        })
    ));
    keys(&mut view, "jkj");
    view.replace(vec![patch, hold]);
    assert!(screen(&view).contains("Diff\n-old\n+new"));
    assert!(
        matches!(keys(&mut view,"a"), Some(Intent::Act{action:Action::Apply,id,..}) if id=="two")
    );
    keys(&mut view, "/missing\r");
    assert!(screen(&view).contains("No matches"));
    assert!(!screen(&view).contains("Inbox Zero"));
    keys(&mut view, "/BUILD:ONE\r");
    assert!(!screen(&view).contains("Review two"));
    keys(&mut view, "/atlas\r");
    assert!(screen(&view).contains("Review two"));
}

#[test]
fn plain_text_paste_does_not_trigger_commands_or_cross_a_revision() {
    let mut view = Inbox::default();
    let mut row = item(
        "draft",
        Payload::Preview {
            before: "A".into(),
            after: "B".into(),
        },
        Action::Steer,
    );
    view.replace(vec![row.clone()]);
    assert!(screen(&view).contains("Before  A\nAfter   B"));
    assert!(keys(&mut view, "a\x1b[200~aq\r\x1b[201~").is_none());
    assert!(matches!(keys(&mut view," \x1b[200~café\n東京\x1b[201~\r"),
        Some(Intent::Act{action:Action::Steer,value:Some(text),..}) if text=="café 東京"));
    row.revision += 1;
    view.replace(vec![row]);
    assert!(screen(&view).contains("Decision changed"));
    assert!(keys(&mut view, "qa\r").is_none());
    keys(&mut view, "\x1b");
    assert!(matches!(keys(&mut view, "p"), Some(Intent::Drill)));
    assert!(matches!(keys(&mut view, "q"), Some(Intent::Quit)));
}

#[test]
fn undo_is_bound_to_a_confirmed_reversible_receipt() {
    let mut view = Inbox::default();
    let mut table = item(
        "sizes",
        Payload::Table {
            columns: vec!["OS".into(), "Size".into()],
            rows: vec![vec!["mac".into(), "15".into()]],
        },
        Action::Defer,
    );
    view.replace(vec![table.clone()]);
    assert!(screen(&view).contains("OS | Size\nmac | 15"));
    assert!(matches!(
        keys(&mut view, "d"),
        Some(Intent::Act {
            action: Action::Defer,
            ..
        })
    ));
    assert!(keys(&mut view, "z").is_none());
    table.state = State::Deferred;
    table.revision += 1;
    table.actions[0].action = Action::Undo;
    view.committed(&table);
    view.replace(vec![table.clone()]);
    assert!(screen(&view).contains("Inbox Zero"));
    view.coverage(Some("disconnected".into()));
    assert!(!screen(&view).contains("Inbox Zero"));
    view.coverage(None);
    assert!(matches!(
        keys(&mut view, "z"),
        Some(Intent::Act {
            action: Action::Undo,
            revision: 8,
            ..
        })
    ));
    table.revision += 1;
    view.replace(vec![table]);
    assert!(!screen(&view).contains("Undo last"));
    assert!(keys(&mut view, "z").is_none());
    keys(&mut view, "\t\t");
    assert!(screen(&view).contains("Review sizes"));
}

#[test]
fn wrapped_choice_stays_visible_above_the_footer() {
    let mut view = Inbox::default();
    let options = Payload::Choice {
        choices: vec!["a long option ".repeat(20), "Blue".into()],
    };
    view.replace(vec![item("color", options, Action::Choose)]);
    keys(&mut view, "\rj");
    let buf = view.paint(Rect::new(0, 0, 26, 10), &Theme::default());
    let frame: String = buf
        .content
        .iter()
        .map(ratatui::buffer::Cell::symbol)
        .collect();
    assert!(frame.contains("> Blue"), "{frame}");
}

#[test]
fn choices_send_exact_values_and_text_is_inert() {
    let mut view = Inbox::default();
    let choice = item(
        "color",
        Payload::Choice {
            choices: vec!["Red".into(), "Blue".into()],
        },
        Action::Choose,
    );
    let mut prompt = item(
        "note",
        Payload::FreeText {
            prompt: "\x1b]52;\u{202e}hello".into(),
        },
        Action::Answer,
    );
    prompt.state = State::InProgress;
    view.replace(vec![choice, prompt]);
    assert!(
        matches!(keys(&mut view,"\rj\r"),Some(Intent::Act{action:Action::Choose,value:Some(s),..}) if s=="Blue")
    );
    keys(&mut view, "\x1b");
    keys(&mut view, "\t");
    assert!(!screen(&view).contains(['\x1b', '\u{202e}']));
    assert!(
        matches!(keys(&mut view,"\rOK\r"),Some(Intent::Act{action:Action::Answer,value:Some(s),..}) if s=="OK")
    );
    for width in [0, 1, 24, 40, 80] {
        for height in 0..12 {
            let _ = view.paint(Rect::new(0, 0, width, height), &Theme::default());
        }
    }
}
