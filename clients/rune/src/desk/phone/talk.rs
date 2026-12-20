//! Talk to Phux, the Action Button's one voice action. What was said starts
//! Claude Code in a new session, on the default host (the one picked in the
//! sheet, else the one attached) in the folder last used there. The sheet
//! can aim it at another host, folder or an existing session instead, and a
//! spoken lead-in does the same: "on powerhouse in tennis, add a login".
use std::path::Path;
use std::time::Instant;

use phux_client_runtime::control::SpawnRequest;
use phux_protocol::ids::SatelliteHost;
use serde_json::{Value, json};

use super::super::{Desk, NoticeKind};
use super::dictation::WAIT;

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
    task: String,
    /// Dictated to this session if it's there; an agent starts if not.
    session: Option<String>,
    host: Option<String>,
    folder: Option<String>,
    since: Instant,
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
                places
                    .iter()
                    .find(|p| names(run, &p.name))
                    .map(|p| p.name.clone())
            })
            .map(|(name, n)| (Some(name), None, n)),
            "in" if folder.is_none() => longest(&words, at + 1, |run| {
                places
                    .iter()
                    .filter(|p| host.as_ref().is_none_or(|h| *h == p.name))
                    .flat_map(|p| &p.folders)
                    .find(|f| {
                        Path::new(f)
                            .file_name()
                            .is_some_and(|base| names(run, &base.to_string_lossy()))
                    })
                    .cloned()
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
            let mut folders: Vec<String> = self
                .prefs
                .get::<String>(&folder_key(&place.name))
                .into_iter()
                .collect();
            if place.here {
                folders.extend(self.focused_cwd());
            }
            for pane in &topology.panes {
                if pane.terminal_id.host().map(SatelliteHost::as_str) == host {
                    folders.extend(pane.cwd.clone().filter(|cwd| !cwd.is_empty()));
                }
            }
            let mut seen = std::collections::HashSet::new();
            folders.retain(|f| seen.insert(f.clone()));
            place.folders = folders;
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
        let sessions: Vec<&str> = self
            .connection
            .topology
            .iter()
            .flat_map(|t| t.sessions.iter().map(|s| s.name.as_str()))
            .collect();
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
        let Some(phone) = self.phone.as_mut().filter(|_| !words.is_empty()) else {
            return;
        };
        phone.agent = Some(Agent {
            task: words,
            session,
            host: talk.host.or(host),
            folder: talk.folder.or(folder),
            since: Instant::now(),
        });
        self.follow_dictation();
    }

    /// The waiting agent, started once attached. True while it waits.
    pub(in crate::desk) fn follow_agent(&mut self) -> bool {
        let Some(agent) = self.phone.as_mut().and_then(|p| p.agent.take()) else {
            return false;
        };
        if agent.since.elapsed() > WAIT {
            let why = format!(
                "Agent not started: the computer didn't answer in time. It was for: {}",
                agent.task
            );
            self.say(NoticeKind::Error, why);
            return false;
        }
        let (Some(topology), Some(client)) =
            (&self.connection.topology, self.connection.client.clone())
        else {
            if let Some(phone) = self.phone.as_mut() {
                phone.agent = Some(agent);
            }
            return true;
        };
        let taken: Vec<String> = topology.sessions.iter().map(|s| s.name.clone()).collect();
        if let Some(session) = &agent.session {
            if taken.contains(session) {
                self.dictate(session, &agent.task);
                return self.phone.as_ref().is_some_and(|p| p.dictation.is_some());
            }
            let why = format!("There's no session {session}, so a new agent has your words.");
            self.say(NoticeKind::Info, why);
        }
        let places = self.talk_places();
        let host = agent.host.unwrap_or_else(|| self.talk_host(&places));
        let Some(place) = places.iter().find(|p| names(&host, &p.name)) else {
            let why = format!(
                "Agent not started: Phux can't reach {host}. It was for: {}",
                agent.task
            );
            self.say(NoticeKind::Error, why);
            return false;
        };
        let folder = match agent.folder {
            // A path as given; a name (from Shortcuts) is one of the host's folders.
            Some(path) if path.starts_with(['/', '~']) => Some(path),
            Some(name) => {
                let found = place.folders.iter().find(|f| {
                    Path::new(f)
                        .file_name()
                        .is_some_and(|base| names(&name, &base.to_string_lossy()))
                });
                if found.is_none() {
                    let why = format!(
                        "No folder {name} open on {}; starting in the last one used.",
                        place.name
                    );
                    self.say(NoticeKind::Info, why);
                }
                found.or_else(|| place.folders.first()).cloned()
            }
            None => place.folders.first().cloned(),
        };
        if let Some(folder) = &folder {
            let _ = self.prefs.set(&folder_key(&place.name), folder);
        }
        let argv = crate::onboarding::agent_argv(&claude_line(&agent.task));
        self.close_inbox();
        self.close_phone_navigation();
        self.close_settings();
        if place.here {
            let name = crate::onboarding::session_name(
                Path::new(folder.as_deref().unwrap_or_default()),
                &taken,
            );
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
            self.spawn_on(
                &client,
                request,
                Some(SatelliteHost::new(place.name.clone())),
            );
        }
        false
    }
}

#[cfg(test)]
mod tests;
