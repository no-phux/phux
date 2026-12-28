//! What a document that its creator wrote has a person do: go to another
//! block or session, or have the document's own block do something.

use phux_client::blocks::{Once, State};
use phux_core::SessionKey;
use phux_core::block::BlockKey;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::Resolve;
use phux_protocol::v2::server::{Resolved, ToClient};

use super::changes::Going;
use super::given::What;
use super::pane::Pane;
use super::paper::Paper;
use super::paper::goal::{Goal, goal_of};
use super::paper::read::Button;
use super::{Server, Turn};

/// How long, in seconds, a button must lie where it is before a press of it
/// counts: a finger may be on its way to what was there before. It is
/// `UNSEEN_NS` of the desktop app.
const UNSEEN: f64 = 0.3;

/// What the arguments of a button are in.
const JSON: &str = "application/json";

/// A linked computer by its name here, and a block of it.
pub(crate) type BlockThere = (String, SessionKey, BlockKey);

/// Which block a link means, which only the server knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Sought {
    request: u32,
    /// As a person writes it: `box/@31`.
    words: String,
    computer: Option<String>,
}

impl Pane {
    /// A button of its text came to its place, or to another.
    pub(crate) fn button_lies(&mut self, key: &str, now: f64) {
        self.lain.insert(key.to_owned(), now);
    }

    /// Forget the places of the buttons that are gone.
    pub(super) fn forget_buttons(&mut self) {
        let Some(Paper::Markdown(page)) = &self.paper else {
            return self.lain.clear();
        };
        let keys: std::collections::BTreeSet<_> =
            page.buttons.iter().map(|button| &button.key).collect();
        self.lain.retain(|key, _| keys.contains(key));
    }

    /// Whether the text still has something that calls the same.
    fn still_has(&self, button: &Button) -> bool {
        let Some(Paper::Markdown(page)) = &self.paper else {
            return false;
        };
        page.buttons.iter().any(|one| one.link == button.link)
    }
}

impl Server {
    /// Have the block on the screen do what a button in its text says, once.
    /// `Some`: why not, for the person.
    pub(crate) fn press(&mut self, button: &Button, now: f64) -> Option<String> {
        let pane = self.pane.as_ref()?;
        let since = *pane.lain.get(&button.key)?;
        if now - since < UNSEEN || !pane.still_has(button) {
            return None;
        }
        let Goal::Do { method, args } = goal_of(&button.link)? else {
            return None;
        };
        if pane.shown.why().is_some() {
            return Some("Its program has ended, so nothing was done.".to_owned());
        }
        // What it shows may be another thing by the time that it answers.
        let block = match self.computer.state() {
            State::Here(_) => super::block_ref(self.host()?, pane.block),
            State::Refused(why) => return What::Change.failed(&why),
            State::Looking { .. } | State::Old => {
                return What::Change.failed(&format!("{} doesn't answer", self.name));
            }
        };
        let args = match serde_json::to_vec(&args) {
            Ok(args) => wire::Opaque::new(JSON, args),
            Err(why) => return What::Change.failed(&why.to_string()),
        };
        self.stays();
        let call = Once::Call {
            block,
            method,
            args,
        };
        self.once(What::Change, call);
        None
    }

    /// Go where a link in the text leads, or ask the server where that is.
    ///
    /// # Errors
    ///
    /// Why not, for the person.
    pub(crate) fn go_way(&mut self, goal: &Goal) -> Result<Turn, String> {
        match goal {
            Goal::Session(name) => {
                let session = self.session_named(name);
                let session = session.ok_or_else(|| format!("There is no session {name}"))?;
                Ok(self.pick_session(session))
            }
            Goal::Block { computer, number } => {
                let place = computer.as_ref().map(|computer| format!("{computer}/"));
                let words = format!("{}@{number}", place.unwrap_or_default());
                self.seek(words, computer.clone())
            }
            Goal::Do { .. } => Ok(Turn::default()),
        }
    }

    fn seek(&mut self, words: String, computer: Option<String>) -> Result<Turn, String> {
        let request = self.computer.number();
        let is_asked = self.computer.say(Resolve {
            request_id: request,
            caller: None,
            words: words.clone(),
            of: None,
            asked_by: None,
        });
        if !is_asked {
            return Err(self.is_silent());
        }
        self.going = Some(Going::Sought(Sought {
            request,
            words,
            computer,
        }));
        Ok(Turn::default())
    }

    fn is_silent(&self) -> String {
        format!("{} doesn't answer now", self.name)
    }

    /// Take where a link leads. `false`: the message is about something else.
    pub(super) fn hear_way(&mut self, message: &ToClient, turn: &mut Turn) -> bool {
        let number = match message {
            ToClient::Resolved(found) => Some(found.request_id),
            ToClient::Failed(failed) => failed.request_id,
            _ => None,
        };
        let sought = |going: &mut Going| matches!(going, Going::Sought(sought) if Some(sought.request) == number);
        let Some(Going::Sought(sought)) = self.going.take_if(sought) else {
            return false;
        };
        match message {
            ToClient::Resolved(found) => self.go_to_found(found, sought, turn),
            ToClient::Failed(failed) => turn.refused.push(failed.message.clone()),
            _ => {}
        }
        true
    }

    fn go_to_found(&mut self, found: &Resolved, sought: Sought, turn: &mut Turn) {
        let ([one], None | Some(false)) = (&found.matches.blocks[..], found.more) else {
            let words = format!("There is no pane {}", sought.words);
            return turn.refused.push(words);
        };
        let session = SessionKey::from_bytes(*one.session.as_bytes());
        let block = BlockKey::from_bytes(*one.block.block.as_bytes());
        match sought
            .computer
            .filter(|_| self.host() != Some(one.block.host))
        {
            Some(computer) => turn.beyond = Some((computer, session, block)),
            None => self.going = Some(Going::To(session, Some(block))),
        }
    }

    /// The connection is gone, and with it the answer.
    pub(super) fn loses_way(&mut self, turn: &mut Turn) {
        let sought = |going: &mut Going| matches!(going, Going::Sought(_));
        if self.going.take_if(sought).is_some() {
            turn.refused.push(self.is_silent());
        }
    }
}
