//! One talk: what phux's server holds of it, and what the one who speaks with
//! the agent has at the other end.

use std::fmt;

use phux_core::OperationId;
use phux_protocol::v2::talk::{Change, Cut};
use phux_resource::creator::{AnswerBy, AnswerVerdict, Ask, AskForm, AskId, CallFailed, Reply};
use tokio::sync::{mpsc, oneshot};

/// Most news that wait. What changes meanwhile goes into the next one.
const NEWS: usize = 8;

/// Most that is asked of a talk at a time.
const WORKS: usize = 32;

/// What goes on in a session.
#[derive(Debug)]
pub enum News {
    /// All there is, in place of what was there.
    Cut(Cut),
    /// What changed since the last news, in this order. It fits into one
    /// [`Chunk`](phux_protocol::v2::talk::Chunk).
    Changes(Vec<Change>),
    /// All that is asked now. What was asked before and is not in here is over.
    Questions(Vec<Question>),
}

/// Something that the agent asks a person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    /// Names it as long as it is asked. It may come again after the talk ended
    /// and began anew.
    pub id: AskId,
    /// The question in one line.
    pub title: String,
    /// More about it.
    pub body: Option<String>,
    /// What an answer looks like.
    pub form: AskForm,
    /// Whether it can be answered through [`Talk::answer`]. Otherwise it is
    /// answered in the agent's terminal.
    pub answerable: bool,
}

impl Question {
    /// It as phux asks it: only a person may answer. `revision` has to be
    /// higher than that of anything the block asked before.
    #[must_use]
    pub fn ask(self, revision: u64) -> Ask {
        Ask {
            id: self.id,
            revision,
            title: self.title,
            body: self.body,
            form: self.form.into(),
            open_in: None,
            answerable: self.answerable,
            answer_by: AnswerBy::Person,
            until: None,
            exact: true,
        }
    }
}

/// Something to do for a talk. Each carries where its answer goes; one that is
/// dropped without it leaves nobody knowing what happened.
pub enum Work {
    /// Say this to the agent. The answer is the id of the entry it became.
    Tell {
        /// Names it: the same one again says nothing more.
        operation: OperationId,
        /// What.
        text: String,
        /// Where the answer goes.
        done: oneshot::Sender<Result<String, CallFailed>>,
    },
    /// End what the agent does. The answer says whether it did anything.
    Stop {
        /// Where the answer goes.
        done: oneshot::Sender<Result<bool, CallFailed>>,
    },
    /// Answer a question.
    Answer {
        /// Which.
        ask: AskId,
        /// With what.
        reply: Reply,
        /// Where the answer goes.
        done: oneshot::Sender<AnswerVerdict>,
    },
}

impl fmt::Debug for Work {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tell {
                operation, text, ..
            } => write!(f, "Tell({operation:?}, {} bytes)", text.len()),
            Self::Stop { .. } => f.write_str("Stop"),
            Self::Answer { ask, .. } => write!(f, "Answer({ask})"),
        }
    }
}

/// What a talk is asked through. Clones are of the same talk.
#[derive(Debug, Clone)]
pub struct Talk(mpsc::Sender<Work>);

/// What a talk says.
#[derive(Debug)]
pub struct Heard(mpsc::Receiver<News>);

/// The other end of both, for whoever speaks with the agent.
#[derive(Debug)]
pub struct Far {
    /// What to do. It ends when nobody asks any more.
    pub works: mpsc::Receiver<Work>,
    /// Where the news go.
    pub news: mpsc::Sender<News>,
}

/// Both ends of a talk.
#[must_use]
pub fn pair() -> (Talk, Heard, Far) {
    let (talk, works) = mpsc::channel(WORKS);
    let (news, heard) = mpsc::channel(NEWS);
    (Talk(talk), Heard(heard), Far { works, news })
}

impl Heard {
    /// The next, or `None` when the talk is over.
    pub async fn next(&mut self) -> Option<News> {
        self.0.recv().await
    }
}

/// Why there is no answer.
enum Lost {
    /// The talk is over, and nobody heard of it.
    Unheard,
    /// It ended before it said what happened.
    Unknown,
}

impl From<Lost> for CallFailed {
    fn from(lost: Lost) -> Self {
        match lost {
            Lost::Unheard => Self::Refused {
                why: "the agent is not connected".to_owned(),
            },
            Lost::Unknown => Self::Unknown {
                why: "the connection to the agent ended".to_owned(),
            },
        }
    }
}

// None of the futures borrows the talk, so that they can go where they are
// waited for.
impl Talk {
    /// Say something to the agent, and get the id of the entry that it is. The
    /// same `operation` again says it once, also after an answer that nobody
    /// knows.
    pub fn tell(
        &self,
        operation: OperationId,
        text: String,
    ) -> impl Future<Output = Result<String, CallFailed>> + Send + use<> {
        let (done, said) = oneshot::channel();
        let work = Work::Tell {
            operation,
            text,
            done,
        };
        let said = ask(self.0.clone(), work, said);
        async { said.await? }
    }

    /// End what the agent does now, and what those do that it started. False
    /// when they did nothing.
    pub fn stop(&self) -> impl Future<Output = Result<bool, CallFailed>> + Send + use<> {
        let (done, said) = oneshot::channel();
        let said = ask(self.0.clone(), Work::Stop { done }, said);
        async { said.await? }
    }

    /// Answer one of its questions.
    pub fn answer(
        &self,
        question: AskId,
        reply: Reply,
    ) -> impl Future<Output = AnswerVerdict> + Send + use<> {
        let (done, said) = oneshot::channel();
        let work = Work::Answer {
            ask: question,
            reply,
            done,
        };
        let said = ask(self.0.clone(), work, said);
        async {
            said.await.unwrap_or_else(|lost| match lost {
                Lost::Unheard => AnswerVerdict::TooLate,
                Lost::Unknown => AnswerVerdict::Unknown,
            })
        }
    }
}

async fn ask<T>(to: mpsc::Sender<Work>, work: Work, said: oneshot::Receiver<T>) -> Result<T, Lost> {
    to.send(work).await.map_err(|_| Lost::Unheard)?;
    // It would hold the talk open.
    drop(to);
    said.await.map_err(|_| Lost::Unknown)
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use tokio::join;

    use super::*;

    type Tested = Result<(), Box<dyn Error>>;

    const ID: OperationId = OperationId::from_bytes([1; 16]);

    #[tokio::test]
    async fn what_is_asked_is_answered() -> Tested {
        let (talk, _heard, mut far) = pair();
        let answers = async {
            while let Some(work) = far.works.recv().await {
                assert!(!format!("{work:?}").contains("secret"));
                match work {
                    Work::Tell { text, done, .. } => drop(done.send(Ok(text))),
                    Work::Stop { done } => drop(done.send(Ok(false))),
                    Work::Answer { done, .. } => drop(done.send(AnswerVerdict::Taken)),
                }
            }
        };
        let id = AskId::new("per_1")?;
        let asks = async move {
            let told = talk.tell(ID, "secret".to_owned()).await;
            assert_eq!(told, Ok("secret".to_owned()));
            assert_eq!(talk.stop().await, Ok(false));
            let verdict = talk.answer(id, Reply::Confirm(true)).await;
            assert_eq!(verdict, AnswerVerdict::Taken);
        };
        join!(asks, answers);
        Ok(())
    }

    /// It does not say that nothing happened when that is not known.
    #[tokio::test]
    async fn a_talk_that_ends_says_what_is_known() -> Tested {
        let (talk, _heard, mut far) = pair();
        let id = AskId::new("per_1")?;
        let answered = talk.answer(id.clone(), Reply::Confirm(true));
        let (stopped, verdict, ()) = join!(talk.stop(), answered, async {
            drop((far.works.recv().await, far.works.recv().await));
        });
        assert!(matches!(stopped, Err(CallFailed::Unknown { .. })));
        assert_eq!(verdict, AnswerVerdict::Unknown);

        drop(far);
        let refused = talk.stop().await;
        assert!(matches!(refused, Err(CallFailed::Refused { .. })));
        let late = talk.answer(id, Reply::Confirm(true)).await;
        assert_eq!(late, AnswerVerdict::TooLate);
        Ok(())
    }

    /// Dropping it is how phux's server ends one, and what is on its way is
    /// still done.
    #[tokio::test]
    async fn the_last_talk_that_is_dropped_ends_it() {
        let (talk, _heard, mut far) = pair();
        let stopped = talk.stop();
        drop(talk);
        let (stopped, ()) = join!(stopped, async {
            let work = far.works.recv().await;
            assert!(far.works.recv().await.is_none());
            if let Some(Work::Stop { done }) = work {
                drop(done.send(Ok(true)));
            }
        });
        assert_eq!(stopped, Ok(true));
    }

    #[test]
    fn only_a_person_answers() -> Tested {
        let question = Question {
            id: AskId::new("per_1")?,
            title: "May it?".to_owned(),
            body: None,
            form: AskForm::Confirm,
            answerable: true,
        };
        let ask = question.ask(7);
        assert_eq!(ask.check(), Ok(()));
        assert_eq!((ask.revision, ask.answer_by), (7, AnswerBy::Person));
        Ok(())
    }
}
