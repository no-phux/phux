//! The question a program asks with its title, and the answer that is typed
//! for it.

use phux_agent_session::asked::AskedPayload;
use phux_core::block::Open;
use phux_core::process::AgentInFront;
use phux_protocol::input::InputEvent;
use phux_protocol::input::key::{KeyAction, KeyEvent, ModSet, PhysicalKey};
use phux_protocol::input::paste::{PasteEvent, PasteTrust};
use phux_protocol::v2::terminal::event_bytes;
use phux_resource::creator::{
    Answer, AnswerBy, AnswerVerdict, Ask, AskForm, AskId, AskOption, Input, InputAct, Reply,
};
use serde::{Deserialize, Serialize};

use super::found::line;
use super::{EVENT, named, typing};

/// Most bytes in an answer. No system lets a program read a shorter line.
const MOST_TYPED: usize = 1000;

/// Most answers a program may propose.
const MOST_PROPOSED: usize = 16;

/// What [`Question::open_named`] changed. `ask` of `None` is the same
/// question again: nothing is told.
#[derive(Debug)]
pub(super) struct Turn {
    pub(super) withdraw: Option<AskId>,
    pub(super) ask: Option<Ask>,
}

impl Turn {
    const fn same() -> Self {
        Self {
            withdraw: None,
            ask: None,
        }
    }

    const fn open(ask: Ask) -> Self {
        Self {
            withdraw: None,
            ask: Some(ask),
        }
    }
}

/// Who asked. An answer is typed for an agent alone, and never after a guess
/// about who else may read it: a shell would run it as a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum By {
    /// The program itself, with its title, and the agent that it is.
    Program(Option<AgentInFront>),
    /// `phux ask`, for whoever ran it.
    Command,
}

impl Default for By {
    fn default() -> Self {
        Self::Program(None)
    }
}

/// What a program asks now, if anything.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Question {
    open: Option<Ask>,
    /// How the program asked it.
    said: Option<AskedPayload>,
    by: By,
    /// The one that was open in the server process before, which the engine may
    /// find once more.
    #[serde(skip)]
    before: Option<AskedPayload>,
    /// Names the next one. A program may use its own name again, and a
    /// question that was settled may not.
    asked: u64,
}

impl Question {
    /// What was carried here from the server process before.
    pub(super) fn goes_on(self) -> Self {
        let before = self.said.clone().filter(|_| self.open.is_some());
        Self { before, ..self }
    }

    pub(super) const fn open(&self) -> Option<&Ask> {
        self.open.as_ref()
    }

    /// The program asks this now, and nothing else any more. `agent` is what
    /// has the terminal meanwhile. Gives what is over and what is open.
    pub(super) fn asks(
        &mut self,
        asked: Option<AskedPayload>,
        agent: Option<AgentInFront>,
    ) -> (Option<AskId>, Option<Ask>) {
        if self
            .before
            .take()
            .is_some_and(|before| asked == Some(before))
        {
            return (None, None);
        }
        self.asked += 1;
        self.said.clone_from(&asked);
        let ask = asked.and_then(|asked| ask_of(asked, self.asked));
        // No client offers what `answer` would refuse.
        let ask = ask.map(|ask| Ask {
            answerable: agent.is_some(),
            ..ask
        });
        self.by = By::Program(agent);
        let had = std::mem::replace(&mut self.open, ask.clone());
        (had.map(|had| had.id), ask)
    }

    /// Open `asked` under `id`. The same id while it is open replaces that
    /// question. Anything else that was open is withdrawn: the last question
    /// wins, as a title does.
    pub(super) fn open_named(&mut self, id: &str, asked: AskedPayload) -> Result<Turn, String> {
        let id = AskId::new(id).map_err(|why| why.to_string())?;
        let fresh = named_ask(&id, asked).ok_or_else(|| "the question is empty".to_owned())?;
        let fresh = Ask {
            answerable: false,
            ..fresh
        };
        self.by = By::Command;
        let Some(open) = &self.open else {
            self.open = Some(fresh.clone());
            return Ok(Turn::open(fresh));
        };
        if open.id != id {
            let withdraw = open.id.clone();
            self.open = Some(fresh.clone());
            return Ok(Turn {
                withdraw: Some(withdraw),
                ask: Some(fresh),
            });
        }
        if same_words(open, &fresh) {
            return Ok(Turn::same());
        }
        let mut fresh = fresh;
        fresh.revision = open.revision.saturating_add(1);
        self.open = Some(fresh.clone());
        Ok(Turn::open(fresh))
    }

    /// The program is gone. Nothing it asked is for a person any more.
    pub(super) fn close(&mut self) -> Option<AskId> {
        self.open.take().map(|ask| ask.id)
    }

    /// What runs there went on, or is over. A hook asks with fixed words and
    /// never takes them back, so this answers it.
    pub(super) fn went_on(&mut self) -> Option<AskId> {
        if self.by == By::Command {
            return self.close();
        }
        None
    }

    /// Type an answer as a person would, if the very agent that asked it has
    /// the terminal, `front`, and reads keys.
    pub(super) fn answer(
        &mut self,
        answer: &Answer,
        typed: &typing::Queue,
        front: Option<AgentInFront>,
    ) -> AnswerVerdict {
        let asks = |ask: &Ask| (&ask.id, ask.revision) == (&answer.ask, answer.revision);
        if !self.open.as_ref().is_some_and(asks) {
            return AnswerVerdict::TooLate;
        }
        let by = match self.by {
            By::Program(by) => by,
            By::Command => {
                return refused("answering `phux ask` does not work on a phux 2.0 server yet");
            }
        };
        let Some(by) = by else {
            return refused(
                "phux types an answer only for an agent it knows, and another program asked; \
                 answer in its terminal",
            );
        };
        if !front.is_some_and(|front| front.is_same(by) && front.reads_keys) {
            return refused(
                "the agent that asked does not read the keyboard now, so the answer was not typed",
            );
        }
        let text = match text_of(&answer.reply, self.open.as_ref()) {
            Ok(text) => text,
            Err(why) => return refused(why),
        };
        if typed.take(&input(&pasted(text))).is_some() {
            return refused("the program does not read what is typed");
        }
        self.open = None;
        match typed.take(&input(&entered())) {
            None => AnswerVerdict::Taken,
            Some(_) => AnswerVerdict::Unknown,
        }
    }
}

fn ask_of(asked: AskedPayload, number: u64) -> Option<Ask> {
    let id = AskId::new(number.to_string()).ok()?;
    named_ask(&id, asked)
}

/// The same question a title opens, under an id the caller chose.
fn named_ask(id: &AskId, asked: AskedPayload) -> Option<Ask> {
    let proposed = asked.suggestions.into_iter();
    let proposed = proposed
        .filter(|text| is_one_line(text))
        .take(MOST_PROPOSED);
    let options: Vec<_> = proposed
        .enumerate()
        .map(|(n, label)| AskOption {
            id: n.to_string(),
            label,
            note: None,
        })
        .collect();
    let form = if options.is_empty() {
        AskForm::Text { multiline: false }
    } else {
        AskForm::Choice {
            options,
            many: false,
            custom: true,
        }
    };
    Some(Ask {
        id: id.clone(),
        revision: 1,
        title: line(&asked.question)?,
        body: None,
        form: Open::Known(form),
        open_in: None,
        answerable: true,
        answer_by: AnswerBy::Person,
        until: None,
        exact: true,
    })
}

/// Whether replacing would change nothing a person reads.
fn same_words(open: &Ask, fresh: &Ask) -> bool {
    open.title == fresh.title && open.form == fresh.form
}

/// Whether it can be typed and entered as it is.
fn is_one_line(text: &str) -> bool {
    !text.trim().is_empty() && text.len() <= MOST_TYPED && !text.chars().any(char::is_control)
}

/// What an answer says in words.
fn text_of(reply: &Open<Reply>, ask: Option<&Ask>) -> Result<String, &'static str> {
    let text = match reply.known() {
        Some(
            Reply::Text(text)
            | Reply::Choice {
                custom: Some(text), ..
            },
        ) => Some(text.clone()),
        Some(Reply::Choice { chosen, .. }) => chosen.first().and_then(|id| label_of(ask?, id)),
        _ => None,
    };
    text.filter(|text| is_one_line(text))
        .ok_or("the answer is empty, too long or more than one line")
}

fn label_of(ask: &Ask, id: &str) -> Option<String> {
    let AskForm::Choice { options, .. } = ask.form.known()? else {
        return None;
    };
    let option = options.iter().find(|option| option.id == id)?;
    Some(option.label.clone())
}

const fn pasted(text: String) -> InputEvent {
    InputEvent::Paste(PasteEvent {
        trust: PasteTrust::Trusted,
        data: text.into_bytes(),
    })
}

const fn entered() -> InputEvent {
    InputEvent::Key(KeyEvent {
        action: KeyAction::Press,
        key: PhysicalKey::Enter,
        mods: ModSet::empty(),
        consumed_mods: ModSet::empty(),
        composing: false,
        text: None,
        unshifted_codepoint: None,
    })
}

fn input(event: &InputEvent) -> Input {
    Input {
        format: named(EVENT),
        body: event_bytes(event).into(),
        act: InputAct::Program,
        operation: None,
        quiet_ms: None,
    }
}

fn refused(why: &str) -> AnswerVerdict {
    AnswerVerdict::Refused {
        why: why.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use phux_agent_session::asked::AskedPayload;
    use phux_core::OperationId;
    use phux_core::block::Open;
    use phux_resource::creator::{Answer, AnswerVerdict, Ask, Reply};

    use super::{AgentInFront, Question, text_of, typing};
    use crate::server2::host::owner;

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
        let (typed, _waiting) = typing::Queue::new();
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
        let mut question = Question::default();
        let ask = question.open_named("go", asked(&["yes"]))?.ask;
        let ask = ask.ok_or("no question")?;
        let verdict = question.answer(&yes_to(&ask), &typed, Some(AGENT));
        assert!(matches!(verdict, AnswerVerdict::Refused { .. }));
        assert!(question.open().is_some());
        Ok(())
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
        let mut ask = |id: &str, payload| {
            let turn = question.open_named(id, payload)?;
            let asks = turn
                .ask
                .map(|ask| (ask.id.as_str().to_owned(), ask.revision));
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
        assert_eq!(other.map(|(id, _)| id).as_deref(), Some("other"));
        assert_eq!(gone.as_deref(), Some("deploy"));
        assert!(ask("", asked(&[])).is_err());
        Ok(())
    }
}
