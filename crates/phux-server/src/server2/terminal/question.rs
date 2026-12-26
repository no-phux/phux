//! The question a program asks with its title, and the answer that is typed
//! for it.

use phux_agent_session::asked::AskedPayload;
use phux_core::block::Open;
use phux_core::process::{Reader, Reads};
use phux_protocol::input::InputEvent;
use phux_protocol::input::key::{KeyAction, KeyEvent, ModSet, PhysicalKey};
use phux_protocol::input::paste::{PasteEvent, PasteTrust};
use phux_protocol::v2::terminal::{Occupant, event_bytes};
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

/// Who asked. A command asks for whatever reads the answer, so its question
/// stays when it has ended.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
enum By {
    /// The program itself, with its title.
    #[default]
    Program,
    /// A command that the first program runs as a part of itself.
    Command,
    /// A command with a group of its own. Whoever started it is a shell,
    /// whatever its name.
    Job,
}

/// What a program asks now, if anything.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Question {
    open: Option<Ask>,
    /// How the program asked it.
    said: Option<AskedPayload>,
    by: By,
    /// [`Reads::edits`], also when the server process before saw it.
    edits: Option<Reader>,
    /// The one that was open in the server process before, which the engine may
    /// find once more.
    #[serde(skip)]
    before: Option<AskedPayload>,
    /// Names the next one. A program may use its own name again, and a
    /// question that was settled may not.
    asked: u64,
    /// A program was last seen that a shell started, which is there again when
    /// that ends.
    has_shell: bool,
    /// The terminal was started with a shell that takes commands.
    in_shell: bool,
}

impl Question {
    pub(super) const fn occupied(&mut self, by: &Occupant) {
        self.in_shell |= by.is_pane_shell;
        self.has_shell = self.in_shell && !by.is_pane_shell;
    }

    /// What was carried here from the server process before.
    pub(super) fn goes_on(self) -> Self {
        let before = self.said.clone().filter(|_| self.open.is_some());
        Self { before, ..self }
    }

    pub(super) const fn open(&self) -> Option<&Ask> {
        self.open.as_ref()
    }

    /// The program asks this now, and nothing else any more. Gives what is over
    /// and what is open.
    pub(super) fn asks(&mut self, asked: Option<AskedPayload>) -> (Option<AskId>, Option<Ask>) {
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
        self.by = By::Program;
        let had = std::mem::replace(&mut self.open, ask.clone());
        (had.map(|had| had.id), ask)
    }

    /// Open `asked` under `id`. The same id while it is open replaces that
    /// question. Anything else that was open is withdrawn: the last question
    /// wins, as a title does.
    pub(super) fn open_named(
        &mut self,
        id: &str,
        asked: AskedPayload,
        front: Option<&Reads>,
    ) -> Result<Turn, String> {
        if self.shell_may_run(front) {
            return Err(
                "the shell there is at its prompt, so nothing would read the answer; ask while a \
                 program there waits for one"
                    .to_owned(),
            );
        }
        let id = AskId::new(id).map_err(|why| why.to_string())?;
        let fresh = named_ask(&id, asked).ok_or_else(|| "the question is empty".to_owned())?;
        self.by = match front {
            Some(front) if !front.is_first => By::Job,
            _ => By::Command,
        };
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

    /// Whether a shell would run what is typed now as a command. One that reads
    /// whole lines at its prompt may always, and so may whoever nobody knows.
    fn shell_may_run(&mut self, front: Option<&Reads>) -> bool {
        let Some(front) = front else {
            return true;
        };
        if front.edits.is_some() {
            self.edits.clone_from(&front.edits);
        }
        let is_shell = front.is_shell || front.is_first && self.by == By::Job;
        let for_itself = front.by.name.is_some() && self.edits.as_ref() == Some(&front.by);
        is_shell && (front.keys || !for_itself)
    }

    /// Type an answer as a person would, if the program still asks. One that
    /// asked by itself has to be there still.
    pub(super) fn answer(
        &mut self,
        answer: &Answer,
        typed: &typing::Queue,
        front: Option<&Reads>,
    ) -> AnswerVerdict {
        let asks = |ask: &Ask| (&ask.id, ask.revision) == (&answer.ask, answer.revision);
        if !self.open.as_ref().is_some_and(asks) {
            return AnswerVerdict::TooLate;
        }
        let has_ended =
            self.has_shell && front.is_some_and(|front| front.is_first) && self.by == By::Program;
        if self.shell_may_run(front) || has_ended {
            // The shell would run it as a command.
            return refused("the program that asked has ended, so it was not typed");
        }
        if self.by != By::Program && front.is_some_and(is_phux) {
            return refused(
                "the command that asked has not ended yet, so nothing reads the answer",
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

/// The command that asks, whose shell reads what comes a moment later.
fn is_phux(front: &Reads) -> bool {
    front.by.name.as_deref() == Some("phux")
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
    use phux_protocol::v2::terminal::Occupant;
    use phux_resource::creator::{Answer, AnswerVerdict, Ask, Reply};

    use super::{Question, Reader, Reads, text_of, typing};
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
        let (_, ask) = question.asks(Some(asked(suggestions)));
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

    /// Whoever asked may end after the last look at what runs, and its shell
    /// would run the answer as a command.
    #[test]
    fn no_answer_is_typed_for_the_shell_of_who_asked() -> Result<(), &'static str> {
        let (typed, _waiting) = typing::Queue::new();
        let phux = reads("phux", "bash");
        let (bash, dash) = (reads("bash", "bash"), reads("dash", "bash"));
        let agent = reads("agent", "bash");
        let own = |name: &str| Reads {
            is_first: false,
            ..reads(name, "bash")
        };
        let prompt = Reads {
            keys: true,
            ..bash.clone()
        };
        let table = [
            (true, false, own("agent"), true),
            (true, false, bash.clone(), false),
            // What the terminal was started with is what asks.
            (false, false, agent.clone(), true),
            // `phux ask` has ended, and `read answer` of its shell waits.
            (true, true, bash, true),
            (true, true, prompt, false),
            (true, true, own("agent"), true),
            // It may as well be the prompt of dash, also of one in another shell.
            (true, true, dash, false),
            (true, true, own("dash"), false),
            // Whatever started `phux ask` as a job is a shell.
            (false, true, agent, false),
            (true, true, own("phux"), false),
        ];
        for (in_shell, by_command, front, is_typed) in table {
            let mut question = Question::default();
            question.occupied(&Occupant {
                is_pane_shell: in_shell,
                ..Occupant::default()
            });
            question.occupied(&Occupant::default());
            let ask = if by_command {
                let turn = question.open_named("go", asked(&["yes"]), Some(&phux));
                turn.ok().and_then(|turn| turn.ask).ok_or("no question")?
            } else {
                asks(&mut question, &["yes"])?
            };
            let answer = Answer {
                ask: ask.id,
                revision: ask.revision,
                operation: OperationId::from_bytes([1; 16]),
                by: owner().attribution(),
                reply: Open::Known(Reply::Text("yes".to_owned())),
            };
            let verdict = question.answer(&answer, &typed, Some(&front));
            assert_eq!(
                verdict == AnswerVerdict::Taken,
                is_typed,
                "{front:?} {verdict:?}"
            );
        }
        Ok(())
    }

    /// `name` reads lines, and `edits` was seen to read keys.
    fn reads(name: &str, edits: &str) -> Reads {
        let reader = |name: &str| Reader {
            pgid: 1,
            name: Some(name.to_owned()),
        };
        Reads {
            by: reader(name),
            is_first: name != "phux",
            is_shell: matches!(name, "bash" | "dash"),
            keys: false,
            edits: Some(reader(edits)),
        }
    }

    /// The next engine finds the question that is still open.
    #[test]
    fn a_question_that_goes_on_is_the_same_one() -> serde_json::Result<()> {
        let mut before = Question::default();
        let open = before.asks(Some(asked(&["yes"]))).1;
        let state = serde_json::to_vec(&before)?;
        let next = || serde_json::from_slice(&state).map(Question::goes_on);
        let mut same = next()?;
        assert_eq!(same.asks(Some(asked(&["yes"]))), (None, None));
        assert_eq!(same.open(), open.as_ref());
        let (over, again) = same.asks(Some(asked(&["yes"])));
        assert_eq!(over, open.clone().map(|open| open.id));
        assert!(again.is_some(), "it was asked again");
        let (over, _) = next()?.asks(None);
        assert_eq!(over, open.map(|open| open.id));
        Ok(())
    }

    /// Core shows no question again that was settled.
    #[test]
    fn a_question_that_is_asked_again_is_another_one() -> Result<(), &'static str> {
        let mut question = Question::default();
        let first = asks(&mut question, &[])?;
        let (over, again) = question.asks(Some(asked(&[])));
        assert_eq!(over.as_ref(), Some(&first.id));
        assert!(again.is_some_and(|again| again.id != first.id));
        assert_eq!(question.asks(None).1, None);
        Ok(())
    }

    /// A method asks under its own id. The same id replaces; another id wins.
    #[test]
    fn asking_again_under_the_same_id_replaces_it() -> Result<(), String> {
        let mut question = Question::default();
        let front = reads("phux", "bash");
        let mut ask = |id: &str, payload| {
            let turn = question.open_named(id, payload, Some(&front))?;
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
