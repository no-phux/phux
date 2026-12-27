//! Talk to Phux, the Action Button's one voice action. What was said starts
//! Claude Code in a new session, on the default host (the one picked in the
//! sheet, else the one attached) in the folder last used there. The sheet
//! can aim it at another host, folder or an existing session instead, and a
//! spoken lead-in does the same: "on powerhouse in tennis, add a login".
use std::path::Path;

use phux_client_runtime::control::SpawnRequest;
use phux_protocol::ids::SatelliteHost;
use serde_json::{Value, json};

use super::super::{Desk, NoticeKind};
use super::wait::{Over, Wait};
#[cfg(feature = "line2")]
use crate::two::Two;

/// The host new voice agents start on, by name.
const DEFAULT_HOST: &str = "talk_host";

/// The folder last used on `host`.
fn folder_key(host: &str) -> String {
    format!("talk_folder:{host}")
}

/// What the sheet sends: the words, and where they go. `None` is the default.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(default)]
pub struct Talk {
    pub words: String,
    /// An existing session: the words are dictated to it, no agent starts.
    pub session: Option<String>,
    pub host: Option<String>,
    pub folder: Option<String>,
}

/// A new agent's task and place, waiting for the computer to attach.
#[derive(Debug, Clone)]
pub struct Agent {
    pub(in crate::desk::phone) task: String,
    /// Dictated to this session if it's there; an agent starts if not.
    pub(in crate::desk::phone) session: Option<String>,
    host: Option<String>,
    folder: Option<String>,
    pub(in crate::desk::phone) wait: Wait,
    /// Where it starts, once this phone is on its way there.
    #[cfg(feature = "line2")]
    pub(in crate::desk::phone) place: Option<Place>,
}

/// A host agents can start on, with the folders its terminals are in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    pub name: String,
    pub here: bool,
    pub folders: Vec<String>,
}

/// `claude` on `task`, as one line for a login shell: single quotes, which
/// POSIX shells and fish read alike.
pub(crate) fn claude_line(task: &str) -> String {
    format!("claude '{}'", task.replace('\'', r"'\''"))
}

/// Lowercase letters and digits only: how a name sounds, not how it's typed.
fn spoken(text: &str) -> String {
    text.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// `said` names `name`: the same sounds, or all but trailing digits
/// ("powerhouse" for `powerhouse-1`).
fn names(said: &str, name: &str) -> bool {
    let (said, name) = (spoken(said), spoken(name));
    !said.is_empty()
        && name
            .strip_prefix(said.as_str())
            .is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit()))
}

/// The one of `all` that `said` names. `mini` is itself before `mini-2`.
fn named<T>(said: &str, all: impl IntoIterator<Item = T>, name: impl Fn(&T) -> &str) -> Option<T> {
    let named = all.into_iter().filter(|one| names(said, name(one)));
    named.min_by_key(|one| name(one).len())
}

/// The last part of a path, as people call it.
fn base(folder: &str) -> &str {
    let base = Path::new(folder).file_name();
    base.and_then(std::ffi::OsStr::to_str).unwrap_or_default()
}

/// The longest run of 1-3 words at `at` that `matches`, and its length.
fn longest<T>(
    words: &[&str],
    at: usize,
    matches: impl Fn(&str) -> Option<T>,
) -> Option<(T, usize)> {
    (1..=3.min(words.len().saturating_sub(at)))
        .rev()
        .find_map(|n| {
            let run = words[at..at + n]
                .iter()
                .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
                .filter(|w| !w.eq_ignore_ascii_case("the"))
                .collect::<Vec<_>>()
                .join(" ");
            matches(&run).map(|found| (found, n))
        })
}

/// A spoken lead-in naming host and folder ("on powerhouse in the tennis
/// app, …"), and the task after it. Only names that exist are taken, so a
/// task that starts "in the readme" is left whole.
pub(crate) fn lead_in(said: &str, places: &[Place]) -> (Option<String>, Option<String>, String) {
    let words: Vec<&str> = said.split_whitespace().collect();
    let (mut host, mut folder, mut at) = (None::<String>, None::<String>, 0);
    while let Some(word) = words.get(at) {
        let word = word
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_lowercase();
        let found = match word.as_str() {
            "on" if host.is_none() => longest(&words, at + 1, |run| {
                named(run, places, |p| &p.name).map(|p| p.name.clone())
            })
            .map(|(name, n)| (Some(name), None, n)),
            "in" if folder.is_none() => longest(&words, at + 1, |run| {
                let there = places
                    .iter()
                    .filter(|p| host.as_ref().is_none_or(|h| *h == p.name));
                named(run, there.flat_map(|p| &p.folders), |f| base(f)).cloned()
            })
            .map(|(path, n)| (None, Some(path), n)),
            _ => None,
        };
        let Some((named_host, named_folder, n)) = found else {
            break;
        };
        host = named_host.or(host);
        folder = named_folder.or(folder);
        at += 1 + n;
    }
    let mut rest = &words[at..];
    if at > 0 {
        while let [first, tail @ ..] = rest {
            let filler = first
                .trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase();
            if !matches!(filler.as_str(), "" | "to" | "and" | "then") {
                break;
            }
            rest = tail;
        }
    }
    (host, folder, rest.join(" "))
}

impl Desk {
    /// The hosts agents can start on: this computer, then the satellites
    /// its hub reaches. Folders are where their terminals are, the last
    /// used first.
    pub(crate) fn talk_places(&self) -> Vec<Place> {
        #[cfg(feature = "line2")]
        if let Some(two) = self.paired_two() {
            return self.with_last_folders(self.places_on(two));
        }
        let here = self.machines.label().to_owned();
        let mut places = vec![Place {
            name: here,
            here: true,
            folders: Vec::new(),
        }];
        let Some(topology) = &self.connection.topology else {
            return places;
        };
        places.extend(topology.reachable_satellites.iter().map(|host| Place {
            name: host.as_str().to_owned(),
            here: false,
            folders: Vec::new(),
        }));
        for place in &mut places {
            let host = (!place.here).then_some(place.name.as_str());
            if place.here {
                place.folders.extend(self.focused_cwd());
            }
            for pane in &topology.panes {
                if pane.terminal_id.host().map(SatelliteHost::as_str) == host {
                    let cwd = pane.cwd.clone().filter(|cwd| !cwd.is_empty());
                    place.folders.extend(cwd);
                }
            }
        }
        self.with_last_folders(places)
    }

    /// The paired computer and those it has linked. Of a linked one the
    /// folders are known once it is on the screen.
    #[cfg(feature = "line2")]
    fn places_on(&self, two: &Two) -> Vec<Place> {
        let linked = two.linked_names().into_iter().map(|name| Place {
            name,
            here: false,
            folders: Vec::new(),
        });
        let mut places = vec![Place {
            name: self.machines.label().to_owned(),
            here: true,
            folders: two.folders(),
        }];
        places.extend(linked);
        places
    }

    /// Each with the folder first that was used there last, and none twice.
    fn with_last_folders(&self, mut places: Vec<Place>) -> Vec<Place> {
        for place in &mut places {
            let last = self.prefs.get::<String>(&folder_key(&place.name));
            place.folders.splice(0..0, last);
            let mut seen = std::collections::HashSet::new();
            place.folders.retain(|f| seen.insert(f.clone()));
        }
        places
    }

    /// Where voice agents start unless told otherwise.
    fn talk_host(&self, places: &[Place]) -> String {
        let chosen = self.prefs.get::<String>(DEFAULT_HOST);
        chosen
            .filter(|name| places.iter().any(|p| p.name == *name))
            .or_else(|| places.first().map(|p| p.name.clone()))
            .unwrap_or_default()
    }

    /// The sheet's menus, as JSON: hosts with their folders (the default
    /// folder first), the default host, and the sessions words can go to.
    pub fn talk_menu(&self) -> Value {
        let places = self.talk_places();
        let sessions: Vec<String> = self
            .connection
            .topology
            .iter()
            .flat_map(|t| t.sessions.iter().map(|s| s.name.clone()))
            .collect();
        #[cfg(feature = "line2")]
        let sessions = self
            .paired_two()
            .map_or(sessions, |two| two.session_names().unwrap_or_default());
        json!({
            "host": self.talk_host(&places),
            "hosts": places.iter().map(|p| json!({"name": p.name, "here": p.here, "folders": p.folders})).collect::<Vec<_>>(),
            "sessions": sessions,
        })
    }

    /// Make `host` where voice agents start.
    pub fn set_talk_host(&mut self, host: &str) {
        let _ = self.prefs.set(DEFAULT_HOST, &host.to_owned());
    }

    /// The sheet's JSON (`Talk`). Unreadable JSON is a bridge bug, said aloud.
    pub fn talk_json(&mut self, request: &str) {
        match serde_json::from_str::<Talk>(request) {
            Ok(talk) => self.talk(talk),
            Err(error) => self.say(NoticeKind::Error, format!("Talk to Phux: {error}")),
        }
    }

    /// Words from the sheet: dictated to a session, or a new agent.
    pub fn talk(&mut self, talk: Talk) {
        let session = talk.session.filter(|s| !s.trim().is_empty());
        let (host, folder, words) = match session {
            Some(_) => (None, None, talk.words.trim().to_owned()),
            None => lead_in(talk.words.trim(), &self.talk_places()),
        };
        let wait = self.new_wait();
        let Some(phone) = self.phone.as_mut().filter(|_| !words.is_empty()) else {
            return;
        };
        phone.agents.push_back(Agent {
            task: words,
            session,
            host: talk.host.or(host),
            folder: talk.folder.or(folder),
            wait,
            #[cfg(feature = "line2")]
            place: None,
        });
        self.follow_dictation();
    }

    /// The agents that wait, the oldest first, each started once the computer
    /// is known. True while one waits. None goes to another computer while
    /// words for a session of this one are on their way.
    pub(in crate::desk) fn follow_agent(&mut self) -> bool {
        if self
            .phone
            .as_ref()
            .is_some_and(|p| !p.dictations.is_empty())
        {
            return true;
        }
        let Some(agent) = self.phone.as_mut().and_then(|p| p.agents.pop_front()) else {
            return false;
        };
        let waits = self.agent_step(agent);
        let Some(phone) = self.phone.as_mut() else {
            return false;
        };
        if let Some(agent) = waits {
            phone.agents.push_front(agent);
        }
        !phone.agents.is_empty() || !phone.dictations.is_empty()
    }

    /// One step: `Some` to keep waiting.
    fn agent_step(&mut self, mut agent: Agent) -> Option<Agent> {
        if let Some(over) = self.wait_over(&mut agent.wait) {
            let late = "the computer didn't answer in time".to_owned();
            #[cfg(feature = "line2")]
            let late = self.two().and_then(Two::why_away).unwrap_or(late);
            let why = match over {
                Over::Late => late,
                Over::Left(computer) => format!("you left {computer} before it began"),
            };
            self.not_started(&why, agent.task);
            return None;
        }
        #[cfg(feature = "line2")]
        if self.shows_two() {
            return self.agent_step_on_two(agent);
        }
        let (Some(topology), Some(client)) =
            (&self.connection.topology, self.connection.client.clone())
        else {
            return Some(agent);
        };
        let taken: Vec<String> = topology.sessions.iter().map(|s| s.name.clone()).collect();
        if agent.session.is_some() {
            return self.words_for_session(agent, &taken);
        }
        let place = self.place_for(&agent)?;
        let (name, argv, folder) = self.agent_for(&place, &agent, &taken);
        if place.here {
            self.create_session_with_lifetime(
                name,
                Some(argv),
                phux_protocol::wire::frame::SessionLifetime::Persistent,
                folder,
            );
        } else {
            let request = SpawnRequest {
                command: Some(argv),
                cwd: folder,
                ..SpawnRequest::default()
            };
            self.spawn_on(&client, request, Some(SatelliteHost::new(place.name)));
        }
        None
    }

    /// Words for a session go there as dictation, one after the other. An
    /// agent has them where there is no such session.
    pub(in crate::desk::phone) fn words_for_session(
        &mut self,
        mut agent: Agent,
        taken: &[String],
    ) -> Option<Agent> {
        let session = agent.session.take()?;
        if !taken.contains(&session) {
            let why = format!("There's no session {session}, so a new agent has your words.");
            self.say(NoticeKind::Info, why);
            return self.agent_step(agent);
        }
        self.dictate(&session, &agent.task);
        None
    }

    /// The host `agent` is for.
    pub(in crate::desk::phone) fn place_for(&mut self, agent: &Agent) -> Option<Place> {
        let places = self.talk_places();
        let host = agent.host.clone();
        let host = host.unwrap_or_else(|| self.talk_host(&places));
        let place = named(&host, places, |p| &p.name);
        if place.is_none() {
            let why = format!("Phux can't reach {host}");
            self.not_started(&why, agent.task.clone());
        }
        place
    }

    /// The name of its session, what runs there, and in which folder. The
    /// pages over the terminal close: it is about to show.
    pub(in crate::desk::phone) fn agent_for(
        &mut self,
        place: &Place,
        agent: &Agent,
        taken: &[String],
    ) -> (String, Vec<String>, Option<String>) {
        let folder = self.folder_to_talk_in(place, agent.folder.as_deref());
        if let Some(folder) = &folder {
            let _ = self.prefs.set(&folder_key(&place.name), folder);
        }
        self.close_inbox();
        self.close_phone_navigation();
        self.close_settings();
        let base = Path::new(folder.as_deref().unwrap_or_default());
        let name = crate::onboarding::session_name(base, taken);
        let argv = crate::onboarding::agent_argv(&claude_line(&agent.task));
        (name, argv, folder)
    }

    /// A path as given; a name (from Shortcuts) is one of the host's folders.
    fn folder_to_talk_in(&mut self, place: &Place, wanted: Option<&str>) -> Option<String> {
        let last = place.folders.first();
        let Some(name) = wanted else {
            return last.cloned();
        };
        if name.starts_with(['/', '~']) {
            return Some(name.to_owned());
        }
        let found = named(name, &place.folders, |f| base(f));
        if found.is_none() {
            let why = format!(
                "No folder {name} open on {}; starting in the last one used.",
                place.name
            );
            self.say(NoticeKind::Info, why);
        }
        found.or(last).cloned()
    }

    pub(in crate::desk::phone) fn not_started(&mut self, why: &str, task: String) {
        let text = format!("Agent not started: {why}. It was for: {task}");
        self.keep_words(&text, task);
    }

    /// Say that what the person said went nowhere. The notice stays until
    /// they copy their words or put it away.
    pub(in crate::desk::phone) fn keep_words(&mut self, text: &str, words: String) {
        let id = self.fail_until_taken(text, "Copy", Self::copy_kept_words);
        let shown: Vec<_> = self.toasts().entries().iter().map(|e| e.id).collect();
        if let Some((phone, id)) = self.phone.as_mut().zip(id) {
            let is_shown = |of: u64| of != id && shown.contains(&of);
            phone.kept_words.retain(|(of, _)| is_shown(*of));
            phone.kept_words.push((id, words));
        }
    }

    /// The button of a notice has no way to the clipboard; the next turn has
    /// ([`Self::take_copied_words`]).
    fn copy_kept_words(&mut self) {
        let id = self.offer_taken();
        let Some(phone) = self.phone.as_mut() else {
            return;
        };
        let at = phone.kept_words.iter().position(|(of, _)| Some(*of) == id);
        phone.copied_words = at.map(|at| phone.kept_words.remove(at).1);
        if let Some(waker) = &self.waker {
            waker();
        }
    }

    pub(in crate::desk) fn take_copied_words(&mut self) -> Option<String> {
        self.phone.as_mut()?.copied_words.take()
    }
}

#[cfg(test)]
mod tests;
