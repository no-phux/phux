//! Serving this machine's ssh-agent to the machine this window is on
//! (`forward-agent` on its `[[remote]]` entry; `docs/ssh.md#ssh-agent`).
//!
//! Each connection offers once. A pane's signature waits in the confirm bar
//! with the others: the approval chord or the button signs, and only once the
//! question has been up for [`QUESTION_ARMING`]; Escape, a minute unanswered,
//! or anything that takes the question down refuses.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;

use phux_client_runtime::Client;
use phux_client_runtime::agent_forward::{
    AgentRequest, AgentServing, Consent, QUESTION_ARMING, Question,
};
use phux_client_runtime::control::{ControlPlane, Status};
use phux_protocol::ids::ResourceId;

use super::{Desk, NoticeKind, Pending, inbox, worker};

enum Due {
    /// Ask the person.
    Ask(Question),
    /// Send the answer to request `id` on the connection `epoch` was.
    Reply {
        epoch: u64,
        id: u64,
        message: Vec<u8>,
    },
    /// The server refused the offer, and why.
    Refused(String),
}

/// One client's forwarded agent.
#[derive(Debug)]
pub(super) struct AgentForward {
    serving: Option<Arc<AgentServing>>,
    /// The connection last offered on.
    offered: Option<u64>,
    /// A refusal was said: a reconnect meets the same one again.
    said: bool,
    /// The question in hand, and since when the confirm bar has shown it.
    asking: Option<(Question, Option<Instant>)>,
    due: (Sender<Due>, Receiver<Due>),
    /// What the config would say, for tests.
    #[cfg(test)]
    test_offer: Option<Offer>,
}

impl Default for AgentForward {
    fn default() -> Self {
        Self {
            serving: None,
            offered: None,
            said: false,
            asking: None,
            due: channel(),
            #[cfg(test)]
            test_offer: None,
        }
    }
}

/// Whose agent to serve, from where, and which of its keys.
#[derive(Clone, Debug)]
struct Offer {
    host: String,
    agent: Result<PathBuf, String>,
    keys: Option<Vec<String>>,
}

impl Desk {
    /// What `config.toml` says to serve to this window's machine. Tests
    /// never read the real file.
    #[cfg(test)]
    fn agent_to_offer(&self) -> Option<Offer> {
        self.connection.agent.test_offer.clone()
    }

    /// What `config.toml` says to serve to this window's machine.
    #[cfg(not(test))]
    fn agent_to_offer(&self) -> Option<Offer> {
        use phux_client_runtime::target;
        // The quick terminal's window may be hidden, with nobody to ask.
        if self.quick.is_some() || self.native.is_some() {
            return None;
        }
        let current = target::RemoteTarget::parse(self.machines.current.as_deref()?).ok()?;
        let remotes = phux_config_core::loader::load_client().ok()?.remote;
        let entry = target::find_entry(&remotes, &current).filter(|entry| entry.forward_agent)?;
        Some(Offer {
            host: entry.name.clone(),
            agent: phux_client_runtime::agent_forward::local_agent(
                phux_client_runtime::connection::ssh_agent(),
            ),
            keys: entry.forward_agent_keys.clone(),
        })
    }

    /// Offer on a connection that is new, and do what the last answers and
    /// questions ask. True when the window changed.
    pub(super) fn pump_agent(&mut self, client: &Arc<Client>) -> bool {
        let mut changed = false;
        let epoch = self.connection.epoch;
        let agent = &mut self.connection.agent;
        if self.connection.status == Status::Attached && agent.offered != Some(epoch) {
            agent.offered = Some(epoch);
            // Its server stopped waiting when that connection ended.
            agent.asking = None;
            if let Some(offer) = self.agent_to_offer() {
                changed |= self.offer_agent(client, offer);
            }
        }
        let due: Vec<Due> = self.connection.agent.due.1.try_iter().collect();
        for due in due {
            match due {
                Due::Ask(question) => self.connection.agent.asking = Some((question, None)),
                Due::Reply {
                    epoch: asked,
                    id,
                    message,
                } if asked == epoch => {
                    let _ = client.with_control(|control| control.agent_reply(id, message));
                }
                Due::Reply { .. } => {}
                Due::Refused(why) => changed |= self.agent_notice(&why),
            }
        }
        changed | self.tend_agent_question()
    }

    fn offer_agent(&mut self, client: &Arc<Client>, offer: Offer) -> bool {
        let host = offer.host.clone();
        if !client.with_control(|control| control.forward_agent_supported()) {
            return self.agent_notice(&format!(
                "{host} does not forward ssh-agents: set [forward] agent = true there."
            ));
        }
        let agent = match offer.agent {
            Ok(agent) => agent,
            Err(why) => {
                return self.agent_notice(&format!("ssh-agent not forwarded to {host}: {why}"));
            }
        };
        let (sender, waker) = (self.connection.agent.due.0.clone(), self.waker.clone());
        let ask = {
            let (sender, waker) = (sender.clone(), waker.clone());
            move |question| {
                // A question with no window left to show it is dropped: a no.
                let _ = sender.send(Due::Ask(question));
                if let Some(waker) = &waker {
                    waker();
                }
            }
        };
        let serving = AgentServing::new(agent, offer.host, offer.keys, Consent::Ask(Box::new(ask)));
        self.connection.agent.serving = Some(Arc::new(serving));
        let Ok(call) = client.with_control(ControlPlane::agent_offer) else {
            return false;
        };
        worker::spawn(sender, waker, move |send| {
            if let Err(why) = pollster::block_on(call) {
                send(Due::Refused(format!(
                    "{host} refused your ssh-agent: {why}"
                )));
            }
        });
        false
    }

    /// Say why nothing is served, once per client.
    fn agent_notice(&mut self, why: &str) -> bool {
        let first = !std::mem::replace(&mut self.connection.agent.said, true);
        if first {
            self.say(NoticeKind::Info, why);
        }
        first
    }

    /// A pane asked: answer off the main thread.
    pub(super) fn agent_request(&self, request: AgentRequest) -> bool {
        let Some(serving) = &self.connection.agent.serving else {
            return false;
        };
        let (epoch, id) = (self.connection.epoch, request.id);
        let (sender, waker) = (self.connection.agent.due.0.clone(), self.waker.clone());
        serving.handle(request, move |answer| {
            let message = answer.message;
            let _ = sender.send(Due::Reply { epoch, id, message });
            if let Some(waker) = &waker {
                waker();
            }
        });
        false
    }

    /// What a pane is called before anything names it: the folder it is
    /// in once the server has said, else just "Pane". Never its raw id
    /// (`@9`), which means nothing to a person.
    pub(crate) fn unnamed_pane(&self, id: &ResourceId) -> String {
        let topology = self.connection.topology.as_ref();
        let cwd = topology.and_then(|t| t.pane(id)?.cwd.as_deref());
        cwd.filter(|cwd| !cwd.is_empty()).map_or_else(
            || "Pane".to_owned(),
            |cwd| phux_client_core::pane_label::folder(cwd).to_owned(),
        )
    }

    /// What the person calls a pane, when anything names it.
    pub(crate) fn pane_called(&self, id: &ResourceId) -> Option<String> {
        let pane = self.connection.topology.as_ref()?.pane(id)?;
        phux_client_core::pane_label::pane_label(
            pane.name.as_deref(),
            pane.title.as_deref(),
            pane.foreground.as_deref(),
            pane.cwd.as_deref(),
        )
    }

    /// Keep the confirm bar and the question in hand together: whatever took
    /// it down refused it, an expired one goes, and one that waited for
    /// another question goes up.
    fn tend_agent_question(&mut self) -> bool {
        let up = matches!(self.pending, Some(Pending::SshSign(_)));
        let over = match &self.connection.agent.asking {
            Some((question, shown)) => {
                Instant::now() >= question.expires || (shown.is_some() && !up)
            }
            None => up,
        };
        if over {
            self.connection.agent.asking = None;
            if up {
                self.pending = None;
            }
            return up;
        }
        if self.pending.is_some() {
            return false;
        }
        let Some((question, _)) = &self.connection.agent.asking else {
            return false;
        };
        let called = question
            .pane
            .as_ref()
            .and_then(|pane| self.pane_called(pane));
        let text = format!(
            "{} wants to sign with your ssh key {}.",
            question.asker(called.as_deref()),
            question.key
        );
        self.pending = Some(Pending::SshSign(text));
        if let Some((_, shown)) = &mut self.connection.agent.asking {
            *shown = Some(Instant::now());
        }
        true
    }

    /// The confirm bar's keys while a signature is asked: the approval chord
    /// signs, Escape refuses, and typing does neither. `None` when none is.
    pub(super) fn agent_sign_key(&mut self, event: &rune::KeyEvent, tx: &rune::Tx) -> Option<bool> {
        if !matches!(self.pending, Some(Pending::SshSign(_))) {
            return None;
        }
        let macos = cfg!(any(target_os = "macos", target_os = "ios"));
        let chord = inbox::decision_chord(event.mods, macos) && !tx.key_repeat();
        Some(match event.key {
            rune::Key::Escape => self.answer_agent_question(false),
            rune::Key::Enter if chord => self.answer_agent_question(true),
            _ => false,
        })
    }

    /// Answer the question up, unless it is too new to sign. True when done.
    pub(super) fn answer_agent_question(&mut self, yes: bool) -> bool {
        let Some((question, Some(shown))) = &self.connection.agent.asking else {
            return false;
        };
        if yes && shown.elapsed() < QUESTION_ARMING {
            return false;
        }
        question.answer(yes);
        self.connection.agent.asking = None;
        self.pending = None;
        true
    }
}

#[cfg(test)]
mod tests;
