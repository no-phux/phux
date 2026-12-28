//! Talk to Phux over protocol 2: an agent for what the person said, on the
//! computer that this phone is paired with or on one that it has linked.

use crate::desk::Desk;
use crate::desk::phone::talk::{Agent, Place};
use crate::server::Server;

impl Desk {
    /// One step: `Some` to keep waiting.
    pub(in crate::desk::phone) fn agent_step_on_server(
        &mut self,
        mut agent: Agent,
    ) -> Option<Agent> {
        let server = match agent.place {
            Some(_) => self.server(),
            None => self.paired_server(),
        };
        if let Some(why) = server.and_then(Server::why_never) {
            self.not_started(&why, agent.task);
            return None;
        }
        let Some(place) = agent.place.clone() else {
            let Some(taken) = self.paired_server().and_then(Server::sessions_now) else {
                return Some(agent);
            };
            if agent.session.is_some() {
                return self.words_for_session(agent, &taken);
            }
            let place = self.place_for(&agent)?;
            self.go_to_talk(&place);
            if !self.shows_place(&place) {
                self.not_started(&format!("Phux can't reach {}", place.name), agent.task);
                return None;
            }
            // It has the whole wait to answer.
            agent.wait.begins();
            agent.place = Some(place);
            return self.agent_step_on_server(agent);
        };
        if !self.shows_place(&place) {
            let why = format!("you left {} before it began", place.name);
            self.not_started(&why, agent.task);
            return None;
        }
        // Its list lacks what is made there now, whose name is taken.
        let server = self.server().filter(|server| !server.is_going());
        let Some((taken, folders)) =
            server.and_then(|server| Some((server.sessions_now()?, server.folders())))
        else {
            return Some(agent);
        };
        let mut place = place;
        place.folders.extend(folders);
        let (name, argv, folder) = self.agent_for(&place, &agent, &taken);
        if let Some(on) = self.phone.server_mut() {
            on.server.start_agent(name, argv, folder, agent.task);
        }
        None
    }

    fn go_to_talk(&mut self, place: &Place) {
        if self.shows_place(place) {
            return;
        }
        self.back_to_paired();
        if !place.here {
            self.open_linked(&place.name, None);
        }
    }

    /// Whether that computer is on the screen.
    fn shows_place(&self, place: &Place) -> bool {
        let is_linked = self.shows_linked();
        let is_it = |server: &Server| place.here || server.name == place.name;
        is_linked != place.here && self.server().is_some_and(is_it)
    }
}
