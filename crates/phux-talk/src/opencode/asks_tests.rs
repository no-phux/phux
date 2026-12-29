#![expect(clippy::indexing_slicing, reason = "a test may panic")]

use std::collections::{BTreeMap, BTreeSet};

use super::*;
use crate::Tested;

fn permission(more: &Value) -> Tested<Question> {
    let mut asked = json!({ "id": "per_1", "sessionID": "ses_1", "action": "shell",
        "resources": ["rm -r x"], "save": ["rm *", "ls *"] });
    for (key, value) in more.as_object().into_iter().flatten() {
        asked[key] = value.clone();
    }
    let asked: Permission = serde_json::from_value(asked)?;
    Ok(asked.question(false).ok_or("no question")?)
}

fn asks(fields: Value) -> Tested<Asks> {
    let mut form = json!({ "id": "frm_1", "sessionID": "ses/1", "title": "Questions" });
    form["fields"] = fields;
    let mut asks = Asks::default();
    asks.form(serde_json::from_value(form)?);
    Ok(asks)
}

fn choice(chosen: &[&str], custom: Option<&str>) -> Reply {
    Reply::Choice {
        chosen: chosen
            .iter()
            .map(|id| (*id).to_owned())
            .collect::<BTreeSet<_>>(),
        custom: custom.map(str::to_owned),
    }
}

fn labels(question: &Question) -> Vec<(&str, Option<&str>)> {
    let AskForm::Choice { options, .. } = &question.form else {
        panic!("{question:?}");
    };
    let options = options.iter();
    options
        .map(|one| (one.label.as_str(), one.note.as_deref()))
        .collect()
}

#[test]
fn a_person_sees_what_they_allow() -> Tested {
    let question = permission(&json!({}))?;
    assert_eq!(question.title, "Allow shell?");
    assert_eq!(question.body.as_deref(), Some("rm -r x"));
    let always = Some("From now on, without a question: rm *, ls *");
    let all = [
        ("Allow once", None),
        ("Always allow", always),
        ("Reject", None),
    ];
    assert_eq!(labels(&question), all);
    assert_eq!(question.ask(1).check(), Ok(()));

    let hidden = json!({ "resources": ["echo hi\x1b]0;\nrm -r x\x07", "a\u{202e}b"] });
    let shown = permission(&hidden)?.body.ok_or("no body")?;
    assert_eq!(shown, "echo hi\\u{1b}]0;\nrm -r x\\u{7}\na\\u{202e}b");
    Ok(())
}

/// What is not shown whole is not agreed to here.
#[test]
fn what_is_too_long_is_answered_elsewhere() -> Tested {
    let nothing = permission(&json!({ "save": [] }))?;
    let long = permission(&json!({ "save": ["x".repeat(MAX_SAVED_BYTES + 1)] }))?;
    assert_eq!(labels(&nothing), [("Allow once", None), ("Reject", None)]);
    assert_eq!(labels(&nothing), labels(&long));

    let long = permission(&json!({ "resources": ["x".repeat(MAX_BODY_BYTES + 1)] }))?;
    assert!(!long.answerable);
    assert_eq!(long.body.as_deref(), Some(ELSEWHERE));
    assert_eq!(long.ask(1).check(), Ok(()));
    Ok(())
}

#[test]
fn a_decision_goes_to_the_session_that_asks() -> Tested {
    let mut asks = Asks::default();
    let asked = json!({ "id": "per_1", "sessionID": "ses_child", "action": "shell" });
    asks.permission(serde_json::from_value(asked)?, true);
    let question = asks.questions().remove(0);
    let body = "Asked by an agent that this one started";
    assert_eq!(question.body.as_deref(), Some(body));
    let asked = asks.get(&question.id).ok_or("not asked")?;
    let sent = asked.sent(&choice(&["once"], None))?;
    assert_eq!(
        sent.path.join("/"),
        "session/ses_child/permission/per_1/reply"
    );
    assert_eq!(sent.body, json!({ "decision": "once" }));
    assert!(asked.sent(&choice(&["ever"], None)).is_err());
    assert!(asked.sent(&Reply::Confirm(true)).is_err());
    asks.remove("per_1");
    assert!(asks.get(&question.id).is_none());
    Ok(())
}

#[test]
fn a_form_with_one_field_is_one_question() -> Tested {
    let asks = asks(
        json!([{ "key": "q0", "title": "Colour", "description": "Which colour?",
        "type": "string", "custom": true, "options": [
            { "value": "Red", "label": "Red", "description": "warm" },
            { "value": "Blue", "label": "Blue" }] }]),
    )?;
    let question = asks.questions().remove(0);
    assert_eq!(question.title, "Which colour?");
    assert_eq!(question.body.as_deref(), Some("Colour"));
    assert_eq!(labels(&question), [("Red", Some("warm")), ("Blue", None)]);
    let asked = asks.get(&question.id).ok_or("not asked")?;
    let said = |reply| asked.sent(&reply).map(|sent| sent.body);
    assert_eq!(
        said(choice(&["Blue"], None)),
        Ok(json!({ "answer": { "q0": "Blue" } }))
    );
    assert_eq!(
        said(choice(&[], Some("Green"))),
        Ok(json!({ "answer": { "q0": "Green" } }))
    );
    Ok(())
}

#[test]
fn a_form_with_more_fields_is_answered_together() -> Tested {
    let options = json!([{ "value": "a", "label": "A" }, { "value": "b", "label": "B" }]);
    let asks = asks(json!([
        { "key": "yes", "type": "boolean", "title": "Sure?" },
        { "key": "many", "type": "multiselect", "options": options, "custom": true },
        { "key": "whole", "type": "integer" },
        { "key": "part", "type": "number", "title": "How much", "description": "of\nit" },
        { "key": "empty", "type": "string" },
        { "key": "must", "type": "string", "required": true },
    ]))?;
    let question = asks.questions().remove(0);
    assert!(question.answerable);
    assert_eq!(question.title, "Questions");
    let AskForm::Several { items } = &question.form else {
        panic!("{question:?}");
    };
    let titles: Vec<_> = items.iter().map(|item| item.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Sure?",
            "many",
            "whole",
            "How much\nof\nit",
            "empty",
            "must"
        ]
    );
    let text = |text: &str| Reply::Text(text.to_owned());
    let mut replies = BTreeMap::from([
        ("yes".to_owned(), Open::Known(Reply::Confirm(false))),
        ("many".to_owned(), choice(&["a", "b"], Some("c")).into()),
        ("whole".to_owned(), text(" 7 ").into()),
        ("part".to_owned(), text("0.5").into()),
        ("empty".to_owned(), text("").into()),
        ("must".to_owned(), text("").into()),
    ]);
    let asked = asks.get(&question.id).ok_or("not asked")?;
    let sent = asked.sent(&Reply::Several(replies.clone()))?;
    let answer =
        json!({ "yes": false, "many": ["a", "b", "c"], "whole": 7, "part": 0.5, "must": "" });
    assert_eq!(sent.body, json!({ "answer": answer }));
    replies.insert("whole".to_owned(), text("x").into());
    let why = asked.sent(&Reply::Several(replies.clone())).unwrap_err();
    assert_eq!(why, "It asks for a whole number");
    replies.remove("whole");
    assert!(asked.sent(&Reply::Several(replies)).is_err());
    Ok(())
}

#[test]
fn what_phux_cannot_ask_is_answered_elsewhere() -> Tested {
    let twice = json!([{ "value": "a", "label": "A" }, { "value": "a", "label": "B" }]);
    for field in [
        json!({ "key": "a", "type": "external", "url": "https://x" }),
        json!({ "key": "a", "type": "string", "when": [{ "key": "b", "op": "eq", "value": 1 }] }),
        json!({ "key": "a", "type": "string", "hidden": true }),
        json!({ "key": "a", "type": "new" }),
        json!({ "key": "a", "type": "string", "options": [{ "value": "\u{1b}", "label": "A" }] }),
        json!({ "key": "a", "type": "string", "options": twice }),
    ] {
        let asks = asks(json!([field]))?;
        let question = asks.questions().remove(0);
        assert!(!question.answerable, "{field}");
        assert_eq!(question.clone().ask(1).check(), Ok(()));
        let asked = asks.get(&question.id).ok_or("not asked")?;
        assert!(asked.sent(&Reply::Confirm(true)).is_err());
    }
    Ok(())
}

#[test]
fn no_more_is_asked_than_a_block_may() -> Tested {
    let mut asks = Asks::default();
    for id in 0..40 {
        let asked = json!({ "id": format!("per_{id}"), "sessionID": "ses_1", "action": "shell" });
        asks.permission(serde_json::from_value(asked)?, false);
    }
    assert_eq!(asks.questions().len(), MAX_OPEN_ASKS);
    asks.remove("per_0");
    assert_eq!(asks.questions()[0].id.as_str(), "per_1");
    let large = json!([{ "key": "a", "type": "string",
        "options": (0..20).map(|n| json!({ "value": n.to_string(), "label": "x".repeat(2500) })).collect::<Vec<_>>() }]);
    let mut asks = Asks::default();
    for id in 0..32 {
        let form = json!({ "id": format!("frm_{id}"), "sessionID": "s", "fields": large });
        asks.form(serde_json::from_value(form)?);
    }
    let told = asks.questions();
    assert!(told.len() > 10 && told.len() < 32 && told.iter().all(|one| one.answerable));
    Ok(())
}
