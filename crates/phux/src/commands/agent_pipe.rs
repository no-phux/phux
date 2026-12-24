//! `phux agent-pipe`: this machine's ssh-agent for a client that attaches
//! elsewhere and cannot serve it itself, as the Blood client
//! (`docs/ssh.md#ssh-agent`). It runs this between two pipes and does the
//! rest: the offer, the question on screen, and the frames.
//!
//! One line each, with ssh-agent messages in hexadecimal. In: `request ID
//! MESSAGE`, and `yes ID` or `no ID` for the question of that request. Out:
//! `ready` once, `ask ID KEY`, and `reply ID MESSAGE` for every request. It
//! ends with its input, and what was still asked then is refused.

use std::io::BufRead as _;
use std::process::ExitCode;
use std::sync::{Arc, Mutex, PoisonError};

use phux_client_runtime::agent_forward::{AgentServing, Consent, Question, local_agent};
use phux_client_runtime::control::forward::AgentRequest;

/// The question the client was last given. Only one is asked at a time.
type Asked = Arc<Mutex<Option<Question>>>;

#[derive(Debug, PartialEq, Eq)]
enum Line {
    Request { id: u64, message: Vec<u8> },
    Answer { id: u64, yes: bool },
}

fn parse(line: &str) -> Option<Line> {
    let mut words = line.split(' ');
    let (verb, id) = (words.next()?, words.next()?.parse().ok()?);
    let line = match verb {
        "request" => Line::Request {
            id,
            message: hex::decode(words.next()?).ok()?,
        },
        "yes" | "no" => Line::Answer {
            id,
            yes: verb == "yes",
        },
        _ => return None,
    };
    words.next().is_none().then_some(line)
}

/// Answer the question of request `id`, if it is still the one asked.
fn answer(asked: &Asked, id: u64, yes: bool) {
    let mut asked = asked.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(question) = asked.take_if(|question| question.request == id) {
        question.answer(yes);
    }
}

pub(crate) fn run(host: &str) -> ExitCode {
    let agent = match local_agent(None) {
        Ok(agent) => agent,
        Err(why) => {
            error!("{why}");
            return ExitCode::FAILURE;
        }
    };
    let asked = Asked::default();
    let asking = Arc::clone(&asked);
    let consent = Consent::Ask(Box::new(move |question: Question| {
        let line = format!("ask {} {}", question.request, question.key);
        // Kept first: its answer may come at once.
        *asking.lock().unwrap_or_else(PoisonError::into_inner) = Some(question);
        outln!("{line}");
    }));
    let keys = super::forward_agent::allowed_keys(host);
    let serving = Arc::new(AgentServing::new(agent, host.to_owned(), keys, consent));
    outln!("ready");
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        match parse(&line) {
            Some(Line::Request { id, message }) => {
                let request = AgentRequest {
                    id,
                    pane: None,
                    message,
                };
                serving.handle(request, move |answer| {
                    if let Some(why) = answer.refused {
                        tracing::info!(%why, "ssh-agent request refused");
                    }
                    outln!("reply {id} {}", hex::encode(answer.message));
                });
            }
            Some(Line::Answer { id, yes }) => answer(&asked, id, yes),
            None => tracing::warn!("not a line of agent-pipe"),
        }
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::{Line, parse};

    #[test]
    fn a_line_is_a_request_or_an_answer_and_nothing_else() {
        let request = Line::Request {
            id: 7,
            message: vec![0x0b, 0xff],
        };
        assert_eq!(parse("request 7 0bff"), Some(request));
        for (line, yes) in [("yes 7", true), ("no 7", false)] {
            assert_eq!(parse(line), Some(Line::Answer { id: 7, yes }));
        }
        for bad in [
            "",
            "yes",
            "yes x",
            "yes 7 8",
            "request 7",
            "request 7 0b0",
            "request 7 zz",
            "maybe 7",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }
}
