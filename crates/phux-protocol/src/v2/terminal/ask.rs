//! A question of whoever runs in a terminal, and the answer to it.

use std::fmt;

use serde::{Deserialize, Serialize};

/// The method that asks a person a question, as a program does with its title.
/// It is asked an [`Asked`] as [`ASK_ARGS`]. Asking again under the same id
/// while that question is open replaces it.
///
/// It answers an [`AskRef`] as [`ANSWER_ARGS`], with the number the question
/// got. The answer to it is never typed: whoever asked reads it with
/// [`ANSWER`].
pub const ASK: &str = "ask";
/// How an [`Asked`] is written: JSON.
pub const ASK_ARGS: &str = "terminal.ask/1";
/// The method that says what became of a question of [`ASK`].
///
/// It is asked an [`AskRef`] and answers an [`AskState`], both as
/// [`ANSWER_ARGS`]. The last 16 that are over are kept in memory and through an
/// upgrade, and nowhere else. After a restart of the server it refuses, and says
/// that the question ended with what ran there. Whoever waits asks again, see [`AskRef::waits`].
pub const ANSWER: &str = "answer";
/// The method that takes a question back, because nobody waits for its answer.
///
/// It is asked an [`AskRef`] as [`ANSWER_ARGS`]. One that is over stays as it
/// is.
pub const UNASK: &str = "unask";
/// How an [`AskRef`] and an [`AskState`] are written: JSON.
pub const ANSWER_ARGS: &str = "terminal.answer/1";

/// How long a question about a link is open, so that no page opens for a
/// program that went away meanwhile.
pub const LINK_SECS: u64 = 60;

/// How often whoever waits for an answer says so ([`AskRef::waits`]).
pub const RENEW_SECS: u64 = 10;
/// How long the server believes it. Then it takes the question back, since a
/// command that was killed cannot do that itself.
pub const LAPSE_SECS: u64 = 30;

/// What [`ASK`] is asked. The text is cleaned as a title question is: one
/// plain line, and at most 16 suggestions that can be typed as one line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    /// Names it within the run. 1 to 128 bytes, and no control character.
    /// Asking again under this id while it is open replaces that question.
    pub id: String,
    /// The question.
    pub question: String,
    /// Suggested answers, in the order they are offered.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub suggestions: Vec<String>,
    /// More than one suggestion may be chosen, and nothing else said. Whoever
    /// asks reads those chosen in the order they are offered, one a line. Goes
    /// only to a host whose `HELLO_OK.features` names
    /// [`ASK_MANY`](crate::v2::ASK_MANY). Says nothing without suggestions.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub many: bool,
    /// The agent in the terminal shows this in a dialog of its own. It is told
    /// to whoever looks, and answered there alone. Refused when no agent has
    /// the terminal or a session there, and while a question of somebody who
    /// waits for its answer is open.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub for_program: bool,
    /// A web page to open on the person's own machine, if they say yes. Goes
    /// only to a host whose `HELLO_OK.features` names
    /// [`OPEN_LINK`](crate::v2::OPEN_LINK). At most 2048 bytes, with a host and
    /// without a user name. Whoever asks reads `yes` or `no`, and yes means that
    /// the person agreed. It is asked for [`LINK_SECS`]. Refused with
    /// suggestions or `for_program`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

/// Which question of [`ASK`] is meant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskRef {
    /// The name it was asked under.
    pub id: String,
    /// The number it got, since a name may be asked again. Without one it is
    /// the last question of that name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
    /// Only for [`ANSWER`]. True says that whoever asked waits for the answer:
    /// from then on the question is taken back unless this is said again within
    /// [`LAPSE_SECS`]. False says that it waits no more, and that the question
    /// stays open for whoever reads the answer later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waits: Option<bool>,
}

/// What became of a question.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum AskState {
    /// Nobody has answered yet.
    Open,
    /// Somebody has.
    Answered {
        /// One line of text. It may be a password.
        answer: String,
    },
    /// It was taken back, or another one was asked in its place.
    Withdrawn,
}

impl fmt::Debug for AskState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Open => "Open",
            Self::Answered { .. } => "Answered(..)",
            Self::Withdrawn => "Withdrawn",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{AskState, Asked};

    #[test]
    fn a_question_leaves_out_what_it_does_not_say() -> serde_json::Result<()> {
        let asked = Asked {
            id: "q1".to_owned(),
            question: "Go?".to_owned(),
            suggestions: vec!["yes".to_owned(), "no".to_owned()],
            many: false,
            for_program: false,
            link: None,
        };
        let text = serde_json::to_string(&asked)?;
        assert_eq!(serde_json::from_str::<Asked>(&text)?, asked);
        assert!(!text.contains("for_program"), "an older server has it not");
        assert!(!text.contains("link"), "nor this");
        assert!(!text.contains("many"), "nor this");
        let bare: Asked = serde_json::from_str(r#"{"id":"q1","question":"Go?"}"#)?;
        assert!(
            bare.suggestions.is_empty() && !bare.many && !bare.for_program && bare.link.is_none()
        );
        Ok(())
    }

    #[test]
    fn an_answer_is_not_in_what_is_logged() -> serde_json::Result<()> {
        let answered = AskState::Answered {
            answer: "yes".to_owned(),
        };
        let text = serde_json::to_string(&answered)?;
        assert_eq!(text, r#"{"state":"answered","answer":"yes"}"#);
        assert!(!format!("{answered:?}").contains("yes"));
        Ok(())
    }
}
