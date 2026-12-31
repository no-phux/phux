use std::collections::BTreeSet;

use phux_agent_session::asked::AskedPayload;
use phux_core::OperationId;
use phux_core::block::Open;
use phux_resource::creator::{Answer, AnswerVerdict, Ask, MAX_ASK_BYTES, Reply, WebLink};
use phux_terminal_api::input::{DetachedInput, InputPort};

use super::{
    Activity, AgentInFront, AskForm, AskRef, AskState, By, Duration, Instant, Kind, LAPSE_SECS,
    LINK_SECS, MAX_STATUS_TEXT_BYTES, MOST_OVER, Question, Stamp, now_stamp, proc_query, text_of,
    typing,
};
use crate::server::host::owner;

fn asked(suggestions: &[&str]) -> AskedPayload {
    AskedPayload {
        id: String::new(),
        question: "Go on?".to_owned(),
        suggestions: suggestions.iter().map(|&text| text.to_owned()).collect(),
        elapsed_seconds: None,
        resource: None,
    }
}

fn asks(question: &mut Question, suggestions: &[&str]) -> Result<Ask, &'static str> {
    let (_, ask) = question.asks(Some(asked(suggestions)), Some(AGENT));
    ask.ok_or("it asks nothing")
}

/// A person never answers half a question without knowing.
#[test]
fn a_long_question_is_there_whole() -> Result<(), String> {
    let mut question = Question::default();
    let mut open = |words: &str| {
        let mut asked = asked(&["yes"]);
        asked.question = words.to_owned();
        let turn = question.open_named("go", asked, Kind::One, By::Command)?;
        Ok::<_, String>(turn.ask.map(|ask| (ask.title, ask.body)))
    };
    let one = "é".repeat(MAX_STATUS_TEXT_BYTES / 2);
    assert_eq!(open(&one)?, Some((one.clone(), None)));
    let long = format!("{one}é");
    let (title, body) = open(&long)?.ok_or("no question")?;
    assert_eq!(body, Some(long.clone()));
    assert!(title.ends_with("é…") && title.len() <= MAX_STATUS_TEXT_BYTES);
    let (_, body) = open(&format!("{long}!"))?.ok_or("the end counts")?;
    assert_eq!(body, Some(format!("{long}!")));

    let lines = open("Drop it?\r\n\tAll\u{1b} of it.\n")?;
    let whole = "Drop it?\n\tAll of it.".to_owned();
    assert_eq!(lines, Some(("Drop it? All of it.".to_owned(), Some(whole))));
    assert!(open(" \n").is_err());
    let why = open(&"a".repeat(MAX_ASK_BYTES));
    assert_eq!(why, Err("the question is over 65536 bytes".to_owned()));
    Ok(())
}

#[test]
fn several_choices_are_read_one_a_line_as_they_were_offered() {
    let mut question = Question::default();
    let labels: Vec<_> = (0..11).map(|n| format!("item {n}")).collect();
    let labels: Vec<_> = labels.iter().map(String::as_str).collect();
    let _ = question.open_named("go", asked(&labels), Kind::Many, By::Command);
    let open = question.open();
    let form = open.and_then(|ask| ask.form.known());
    let is_many = matches!(
        form,
        Some(AskForm::Choice {
            many: true,
            custom: false,
            ..
        })
    );
    assert!(is_many, "{form:?}");
    let reply = |ids: &[&str]| {
        Open::Known(Reply::Choice {
            chosen: ids.iter().map(|id| (*id).to_owned()).collect(),
            custom: None,
        })
    };
    let read = text_of(&reply(&["10", "2"]), open);
    assert_eq!(read.as_deref(), Ok("item 2\nitem 10"));
    assert!(text_of(&reply(&[]), open).is_err());
}

/// What a program proposes and a person says ends in a terminal, where a
/// second line would be a second answer.
#[test]
fn only_one_plain_line_is_typed() -> Result<(), &'static str> {
    let mut question = Question::default();
    let ask = asks(&mut question, &["yes", "no\rrm x"])?;
    let chose = |id: &str| {
        let chosen = BTreeSet::from([id.to_owned()]);
        text_of(
            &Open::Known(Reply::Choice {
                chosen,
                custom: None,
            }),
            Some(&ask),
        )
    };
    assert_eq!(chose("0"), Ok("yes".to_owned()));
    assert!(chose("1").is_err());
    for text in ["", " ", "a\nb", "a\u{1b}[201~b"] {
        let reply = Open::Known(Reply::Text(text.to_owned()));
        assert!(text_of(&reply, Some(&ask)).is_err(), "{text:?}");
    }
    Ok(())
}

const AGENT: AgentInFront = AgentInFront {
    pgid: 7,
    started: 70,
    reads_keys: true,
};

/// Whatever else has the terminal may be a shell, which would run the
/// answer as a command.
#[test]
fn an_answer_is_typed_for_the_agent_that_asked_and_nobody_else() -> Result<(), String> {
    let (typed, _waiting) = typing::Queue::new(InputPort::new(DetachedInput::default()));
    let reads_lines = AgentInFront {
        reads_keys: false,
        ..AGENT
    };
    let other = AgentInFront { pgid: 8, ..AGENT };
    let later = AgentInFront {
        started: 71,
        ..AGENT
    };
    let table = [
        (Some(AGENT), Some(AGENT), true),
        // It asks before it reads keys.
        (Some(reads_lines), Some(AGENT), true),
        (Some(AGENT), Some(reads_lines), false),
        (Some(AGENT), Some(other), false),
        (Some(AGENT), Some(later), false),
        (Some(AGENT), None, false),
        (None, Some(AGENT), false),
        (None, None, false),
    ];
    for (asker, front, is_typed) in table {
        let mut question = Question::default();
        let ask = question.asks(Some(asked(&["yes"])), asker).1;
        let ask = ask.ok_or("it asks nothing")?;
        assert_eq!(ask.answerable, asker.is_some());
        let verdict = question.answer(&yes_to(&ask), &typed, front);
        let is_taken = verdict == AnswerVerdict::Taken;
        assert_eq!(is_taken, is_typed, "{asker:?} {front:?} {verdict:?}");
        assert_eq!(question.open().is_none(), is_typed, "it stays open");
    }
    Ok(())
}

fn of(id: &str, revision: Option<u64>) -> AskRef {
    AskRef {
        id: id.to_owned(),
        revision,
        waits: None,
    }
}

/// Whoever ran `phux ask` reads the answer, and nobody types it, whatever
/// has the terminal.
#[test]
fn an_answer_to_a_command_is_kept_and_not_typed() -> Result<(), String> {
    // Nothing can be typed there.
    let (typed, _) = typing::Queue::new(InputPort::new(DetachedInput::default()));
    let mut question = Question::default();
    let asks = |question: &mut Question| {
        let turn = question.open_named("go", asked(&["yes"]), Kind::One, By::Command)?;
        turn.ask.ok_or("no question").map_err(str::to_owned)
    };
    let first = asks(&mut question)?;
    let at = of("go", Some(first.revision));
    assert_eq!(question.state_of(&at), Some(AskState::Open));
    let verdict = question.answer(&yes_to(&first), &typed, Some(AGENT));
    assert_eq!(verdict, AnswerVerdict::Taken);
    let yes = AskState::Answered {
        answer: "yes".to_owned(),
    };
    assert_eq!(question.state_of(&at), Some(yes.clone()));
    assert!(!format!("{question:?}").contains("yes"), "it may be secret");

    // The same name is another question, and has no answer yet.
    let second = asks(&mut question)?;
    assert!(second.revision > first.revision);
    assert_eq!(question.state_of(&of("go", None)), Some(AskState::Open));
    assert_eq!(question.state_of(&at), Some(yes));
    assert_eq!(question.take_back(&at), None, "a late one is no harm");
    let second = of("go", Some(second.revision));
    assert!(question.take_back(&second).is_some());
    assert_eq!(question.state_of(&second), Some(AskState::Withdrawn));
    for _ in 0..MOST_OVER {
        let ask = asks(&mut question)?;
        question.answer(&yes_to(&ask), &typed, None);
    }
    assert_eq!(question.state_of(&second), None);
    assert_eq!(question.state_of(&of("other", None)), None);
    Ok(())
}

/// A command that was killed says nothing more. One that gave up said so, and
/// one that never waited promised nothing.
#[test]
fn a_question_is_over_when_whoever_waited_for_it_is_gone() -> Result<(), String> {
    let long_ago = || {
        let ago = Duration::from_secs(LAPSE_SECS);
        Instant::now().checked_sub(ago).ok_or("no such time")
    };
    for (says, is_over) in [
        (&[][..], false),
        (&[true], true),
        (&[true, false], false),
        (&[false, true], true),
    ] {
        let mut question = Question::default();
        question.open_named("go", asked(&["yes"]), Kind::One, By::Command)?;
        for &waits in says {
            question.hears(&AskRef {
                waits: Some(waits),
                ..of("go", None)
            });
        }
        assert_eq!(question.lapse(), None, "it has just said so");
        // The next server process gives it the whole time again.
        let kept = serde_json::to_vec(&question).map_err(|why| why.to_string())?;
        let kept: Question = serde_json::from_slice(&kept).map_err(|why| why.to_string())?;
        let mut kept = kept.goes_on();
        assert_eq!(kept.lapses().is_some(), is_over);
        assert_eq!(kept.lapse(), None);

        question.heard = long_ago()?;
        assert_eq!(question.lapse().is_some(), is_over, "{says:?}");
        let state = if is_over {
            AskState::Withdrawn
        } else {
            AskState::Open
        };
        assert_eq!(question.state_of(&of("go", None)), Some(state));
        // Nobody waits for the next one yet.
        question.open_named("next", asked(&[]), Kind::One, By::Command)?;
        assert_eq!(question.lapses(), None);
    }
    Ok(())
}

/// An agent may ask with `phux ask --wait` in the background, and its hook
/// tells of a dialog, or its title changes, before anybody has answered.
#[test]
fn a_question_that_somebody_waits_for_is_not_taken_back_by_the_agent() -> Result<(), String> {
    let mut question = Question::default();
    let ask = question
        .open_named("go", asked(&["yes"]), Kind::One, By::Command)?
        .ask;
    let dialog = By::Dialog {
        agent: Some(AGENT),
        waits: true,
    };
    assert!(
        question
            .open_named("other", asked(&[]), Kind::One, dialog)
            .is_err()
    );
    assert_eq!(question.asks(Some(asked(&[])), Some(AGENT)), (None, None));
    assert_eq!(question.asks(None, None), (None, None));
    assert_eq!(question.agent_is(Activity::Working), None);
    assert_eq!(question.went_on(), None);
    assert_eq!(question.open(), ask.as_ref());
    Ok(())
}

/// That it is idle is no guess if the agent says so. The hook may be slower
/// than what it asks about, and a dialog that nobody saw it wait with stays.
#[test]
fn a_dialog_that_was_refused_is_over_when_its_agent_says_it_is_idle() -> Result<(), String> {
    let mut question = Question::default();
    for (waits, over) in [(true, true), (false, false)] {
        let dialog = By::Dialog {
            agent: Some(AGENT),
            waits,
        };
        let ask = question
            .open_named("go", asked(&["yes"]), Kind::One, dialog)?
            .ask;
        let ask = ask.map(|ask| ask.id).filter(|_| over);
        assert_eq!(question.agent_says(Activity::Idle), ask, "{waits}");
    }
    Ok(())
}

/// However the agent got its answer, nobody has to give another.
#[test]
fn a_dialog_is_over_when_its_agent_goes_on() -> Result<(), String> {
    let (typed, _waiting) = typing::Queue::new(InputPort::new(DetachedInput::default()));
    let dialog = By::Dialog {
        agent: Some(AGENT),
        waits: false,
    };
    let mut question = Question::default();
    let ask = question
        .open_named("go", asked(&["yes"]), Kind::One, dialog)?
        .ask;
    let ask = ask.ok_or("no question")?;
    assert_eq!(question.state_of(&of("go", None)), None, "nobody reads it");
    // Enter would take what its menu has marked, also for "no".
    assert!(!ask.answerable);
    let refused = question.answer(&yes_to(&ask), &typed, Some(AGENT));
    assert!(matches!(refused, AnswerVerdict::Refused { .. }));
    // The hook may be faster than the screen.
    assert_eq!(question.agent_is(Activity::Working), None);
    assert_eq!(question.agent_is(Activity::NeedsYou), None);
    assert_eq!(question.agent_is(Activity::Idle), None);
    assert_eq!(question.agent_is(Activity::Working), Some(ask.id));

    let ask = question
        .open_named("go", asked(&["yes"]), Kind::One, dialog)?
        .ask;
    assert_eq!(question.went_on(), ask.map(|ask| ask.id), "it says so");
    Ok(())
}

#[test]
fn what_an_agent_asked_goes_with_it() {
    let mut question = Question::default();
    let pid = i32::try_from(std::process::id()).unwrap_or_default();
    let here = AgentInFront {
        pgid: pid,
        started: proc_query::process_start_time(pid).unwrap_or_default(),
        reads_keys: true,
    };
    let gone = AgentInFront {
        started: here.started + 1,
        ..here
    };
    question.asks(Some(asked(&[])), Some(here));
    assert_eq!(question.close_if_gone(), None);
    question.asks(Some(asked(&[])), Some(gone));
    assert!(question.close_if_gone().is_some());
    // Nobody knows who that was.
    question.asks(Some(asked(&[])), None);
    assert_eq!(question.close_if_gone(), None);
}

fn yes_to(ask: &Ask) -> Answer {
    Answer {
        ask: ask.id.clone(),
        revision: ask.revision,
        operation: OperationId::from_bytes([1; 16]),
        by: owner().attribution(),
        reply: Open::Known(Reply::Text("yes".to_owned())),
    }
}

/// The next engine finds the question that is still open.
#[test]
fn a_question_that_goes_on_is_the_same_one() -> serde_json::Result<()> {
    let mut before = Question::default();
    let open = before.asks(Some(asked(&["yes"])), Some(AGENT)).1;
    let state = serde_json::to_vec(&before)?;
    let next = || serde_json::from_slice(&state).map(Question::goes_on);
    let mut same = next()?;
    assert_eq!(same.asks(Some(asked(&["yes"])), Some(AGENT)), (None, None));
    assert_eq!(same.open(), open.as_ref());
    let (over, again) = same.asks(Some(asked(&["yes"])), Some(AGENT));
    assert_eq!(over, open.clone().map(|open| open.id));
    assert!(again.is_some(), "it was asked again");
    let (over, _) = next()?.asks(None, None);
    assert_eq!(over, open.map(|open| open.id));
    Ok(())
}

/// Core shows no question again that was settled.
#[test]
fn a_question_that_is_asked_again_is_another_one() -> Result<(), &'static str> {
    let mut question = Question::default();
    let first = asks(&mut question, &[])?;
    let (over, again) = question.asks(Some(asked(&[])), Some(AGENT));
    assert_eq!(over.as_ref(), Some(&first.id));
    assert!(again.is_some_and(|again| again.id != first.id));
    assert_eq!(question.asks(None, None).1, None);
    Ok(())
}

/// A method asks under its own id. The same id replaces; another id wins.
#[test]
fn asking_again_under_the_same_id_replaces_it() -> Result<(), String> {
    let mut question = Question::default();
    let before = question.asked;
    let mut ask = |id: &str, payload| {
        let turn = question.open_named(id, payload, Kind::One, By::Command)?;
        let asks = turn
            .ask
            .map(|ask| (ask.id.as_str().to_owned(), ask.revision - before));
        Ok::<_, String>((asks, turn.withdraw.map(|id| id.as_str().to_owned())))
    };
    let deploy = |revision| Some(("deploy".to_owned(), revision));
    assert_eq!(ask("deploy", asked(&["yes"]))?, (deploy(1), None));
    let same = ask("deploy", asked(&["yes"]))?;
    assert_eq!(same, (None, None), "the same words are not a new question");
    let mut changed = asked(&["no"]);
    changed.question = "Stop?".to_owned();
    assert_eq!(ask("deploy", changed)?, (deploy(2), None));
    let (other, gone) = ask("other", asked(&[]))?;
    assert_eq!(other, Some(("other".to_owned(), 3)), "it only grows");
    assert_eq!(gone.as_deref(), Some("deploy"));
    assert!(ask("", asked(&[])).is_err());
    Ok(())
}

/// Whoever asked may be gone, and no page is to open for nobody. The server took
/// it off the list by then, so the same words are a new question.
#[test]
fn a_question_about_a_link_is_over_after_a_while() -> Result<(), String> {
    let mut question = Question::default();
    let link = WebLink::new("https://acme.example/").map_err(|why| why.why)?;
    let turn = question.open_named("page", asked(&[]), Kind::Link(link.clone()), By::Command)?;
    let ask = turn.ask.ok_or("no question")?;
    assert_eq!(ask.form, Open::Known(AskForm::OpenLink));
    let left = ask.until.ok_or("it stays")?.0.saturating_sub(now_stamp().0);
    assert!((1..=LINK_SECS * 1000).contains(&left), "{left}");

    let dialog = By::Dialog {
        agent: Some(AGENT),
        waits: false,
    };
    let early = question.open_named("other", asked(&[]), Kind::One, dialog);
    assert!(early.is_err(), "somebody waits");
    let over = Ask {
        until: Some(Stamp(1)),
        ..ask
    };
    question.open = Some(over.clone());
    let of = AskRef {
        id: "page".to_owned(),
        revision: None,
        waits: None,
    };
    assert_eq!(question.state_of(&of), Some(AskState::Withdrawn));
    question.open = Some(over);
    let again = question.open_named("page", asked(&[]), Kind::Link(link), By::Command)?;
    assert!(again.ask.is_some_and(|ask| ask.revision > turn.revision));
    Ok(())
}

/// The next run is told the names, never the words, and which one was open.
#[test]
fn the_next_run_knows_what_was_asked_before() -> Result<(), String> {
    let mut question = Question::default();
    let mut open = |id: &str| question.open_named(id, asked(&[]), Kind::One, By::Command);
    open("first")?;
    open("second")?;
    let names = question.names();
    let told: Vec<_> = names.iter().map(|it| (&*it.id, it.is_open)).collect();
    assert_eq!(told, [("first", false), ("second", true)]);

    let mut next = Question::after(names);
    let of = |id: &str| AskRef {
        id: id.to_owned(),
        revision: None,
        waits: None,
    };
    assert!(next.is_lost(&of("second")) && !next.is_lost(&of("third")));
    assert_eq!(next.state_of(&of("second")), None);
    // Asked again, it is a question like any other.
    next.open_named("second", asked(&[]), Kind::One, By::Command)?;
    assert_eq!(next.state_of(&of("second")), Some(AskState::Open));
    for n in 0..2 * MOST_OVER {
        next.open_named(&n.to_string(), asked(&[]), Kind::One, By::Command)?;
    }
    assert_eq!(next.names().len(), MOST_OVER);
    // What a program asks with its title it asks again itself.
    let mut program = Question::default();
    asks(&mut program, &["yes"])?;
    assert_eq!(program.names(), []);
    Ok(())
}

/// The server before may have had no place for them, so they are stored again.
#[tokio::test]
async fn the_names_are_stored_after_an_upgrade() {
    let question = Question::default().goes_on();
    let told = question.renamed.notified();
    let told = tokio::time::timeout(std::time::Duration::ZERO, told).await;
    assert!(told.is_ok());
}
