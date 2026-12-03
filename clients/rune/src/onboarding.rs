//! First-run onboarding without a window: its steps and which of them show,
//! and what the phux CLI's `--json` answers say. The desk runs the commands;
//! everything read from them is parsed here, loosely, so a newer or older CLI
//! with extra or missing fields still reads.
//!
//! - `phux skill setup|status --json`: per agent
//!   `{agent, detected, skill:{path, state}, hook:{state, reason?}}`.
//! - `phux agent install-shim --all --json`: per agent `{agent, state}`.
//! - `phux server permissions --json`: `{bundle, responsible_path, permissions:[{service,
//!   status}]}`, or the bare array.
//! - `phux server permissions --open SERVICE`: prints the server's bundle.
//! - `phux migrate --json --agent ID`: `{sources, agent, config_path,
//!   launched:{session?, pane?}|null, prompt_bytes}`.

use std::path::Path;

use serde_json::Value;

/// The steps, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Welcome,
    Look,
    Agents,
    Migrate,
    Machines,
    Done,
}

impl Step {
    const ALL: [Self; 6] = [
        Self::Welcome,
        Self::Look,
        Self::Agents,
        Self::Migrate,
        Self::Machines,
        Self::Done,
    ];

    /// As stored in the app's settings.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Welcome => "welcome",
            Self::Look => "look",
            Self::Agents => "agents",
            Self::Migrate => "migrate",
            Self::Machines => "machines",
            Self::Done => "done",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|step| step.id() == id)
    }

    /// Bringing your setup over needs an agent to do it.
    pub const fn shown(self, agents: bool) -> bool {
        !matches!(self, Self::Migrate) || agents
    }

    pub fn next(self, agents: bool) -> Option<Self> {
        let at = Self::ALL.iter().position(|s| *s == self)?;
        Self::ALL[at + 1..]
            .iter()
            .copied()
            .find(|s| s.shown(agents))
    }

    pub fn back(self, agents: bool) -> Option<Self> {
        let at = Self::ALL.iter().position(|s| *s == self)?;
        Self::ALL[..at]
            .iter()
            .rev()
            .copied()
            .find(|s| s.shown(agents))
    }
}

/// Whether this computer has the privacy panes the permissions card is about.
pub(crate) const PERMISSIONS: bool = cfg!(target_os = "macos");

/// What the steps promise, naming permissions only where there are some.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Promise {
    pub welcome: &'static str,
    pub agents_title: &'static str,
    pub agents_lead: &'static str,
    /// Settings → Get started.
    pub get_started: &'static str,
}

pub(crate) const PROMISE: Promise = promise(PERMISSIONS);

pub(crate) const fn promise(permissions: bool) -> Promise {
    if permissions {
        Promise {
            welcome: "Pick a look, give your agents the phux skill and the permissions they \
                      need, bring your key bindings with you and add your other machines.",
            agents_title: "Agents & permissions",
            agents_lead: "Give your agents the phux skill, and phux the access they ask for.",
            get_started: "The look, the phux agent skill, permissions, your key bindings and \
                          your other machines, step by step.",
        }
    } else {
        Promise {
            welcome: "Pick a look, give your agents the phux skill, bring your key bindings \
                      with you and add your other machines.",
            agents_title: "Agents",
            agents_lead: "Give your agents the phux skill so they can drive phux.",
            get_started: "The look, the phux agent skill, your key bindings and your other \
                          machines, step by step.",
        }
    }
}

/// Whether the server outlives logout and reboot only as a systemd user
/// service (`phux service install`), so the last step offers one.
pub(crate) const KEEP_ALIVE: bool = cfg!(target_os = "linux");

/// The agents the migration can hand the work to, in tile order.
pub(crate) const MIGRATORS: [&str; 3] = ["claude", "codex", "opencode"];

/// The agents the last step can start, in tile order.
pub(crate) const STARTERS: [&str; 4] = ["claude", "codex", "opencode", "pi"];

/// The agents found on this computer that the last step can start.
pub(crate) fn starters(skills: &[AgentSkill]) -> Vec<&'static str> {
    found(&STARTERS, skills)
}

fn found(ids: &[&'static str], skills: &[AgentSkill]) -> Vec<&'static str> {
    ids.iter()
        .copied()
        .filter(|id| skills.iter().any(|s| s.detected && s.agent == *id))
        .collect()
}

/// A pane's argv running `agent` the way a terminal would: through the
/// user's login shell, so it finds the agent and the keys set up there.
pub(crate) fn agent_argv(agent: &str) -> Vec<String> {
    let script = r#"exec "${SHELL:-/bin/sh}" -lic "$0""#;
    ["/bin/sh", "-c", script, agent].map(str::to_owned).to_vec()
}

/// An agent's name as people say it.
pub(crate) fn agent_name(id: &str) -> String {
    match id {
        "claude" => "Claude Code".to_owned(),
        "codex" => "Codex".to_owned(),
        "opencode" => "OpenCode".to_owned(),
        "pi" => "Pi".to_owned(),
        other => other.to_owned(),
    }
}

/// A CLI too old for a command says so in clap's words; anything else is a
/// real failure worth showing.
pub(crate) fn unsupported(error: &str) -> bool {
    [
        "unrecognized subcommand",
        "unexpected argument",
        "unknown subcommand",
        "no such command",
        "phux is not installed",
    ]
    .iter()
    .any(|words| error.contains(words))
}

fn json(bytes: &[u8]) -> Result<Value, String> {
    serde_json::from_slice(bytes).map_err(|error| format!("phux printed no JSON: {error}"))
}

fn string(value: &Value, key: &str) -> Option<String> {
    value[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// The list in `value`: the value itself, or the first array under one of `keys`.
fn list<'a>(value: &'a Value, keys: &[&str]) -> &'a [Value] {
    value
        .as_array()
        .or_else(|| keys.iter().find_map(|key| value[*key].as_array()))
        .map_or(&[], Vec::as_slice)
}

/// One agent's skill and hook, as `phux skill status` or `setup` left them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AgentSkill {
    pub agent: String,
    pub detected: bool,
    pub skill: Option<String>,
    pub hook: Option<String>,
    pub reason: Option<String>,
}

impl AgentSkill {
    /// Whether the skill is in place, whatever the last run did to it.
    pub fn installed(&self) -> bool {
        const IN_PLACE: [&str; 9] = [
            "installed",
            "present",
            "current",
            "up_to_date",
            "unchanged",
            "updated",
            "created",
            "replaced",
            "ok",
        ];
        self.skill.as_deref().is_some_and(|s| IN_PLACE.contains(&s))
    }

    /// What to say about it beside its name.
    pub fn label(&self) -> &'static str {
        match self.skill.as_deref() {
            _ if self.installed() => "Installed",
            Some("stale" | "conflict") => "Needs update",
            _ => "Not installed",
        }
    }

    /// The hook's state, for the label's tooltip.
    pub fn hook_detail(&self) -> Option<String> {
        match (&self.hook, &self.reason) {
            (_, Some(reason)) => Some(format!("Hook: {reason}")),
            (Some(hook), None) => Some(format!("Hook: {}", hook.replace('_', " "))),
            (None, None) => None,
        }
    }
}

pub(crate) fn parse_skills(bytes: &[u8]) -> Result<Vec<AgentSkill>, String> {
    let value = json(bytes)?;
    Ok(list(&value, &["agents", "results"])
        .iter()
        .filter_map(|row| {
            Some(AgentSkill {
                agent: string(row, "agent")?,
                detected: row["detected"].as_bool().unwrap_or(false),
                skill: string(&row["skill"], "state").or_else(|| string(row, "skill")),
                hook: string(&row["hook"], "state"),
                reason: string(&row["hook"], "reason"),
            })
        })
        .collect())
}

/// The agents `phux agent install-shim --json` left launching inside phux.
pub(crate) fn parse_shims(bytes: &[u8]) -> Result<Vec<String>, String> {
    let value = json(bytes)?;
    Ok(list(&value, &["agents"])
        .iter()
        .filter(|row| {
            matches!(
                row["state"].as_str(),
                Some("installed" | "upgraded" | "reinstalled")
            )
        })
        .filter_map(|row| string(row, "agent"))
        .collect())
}

/// The agents found on this computer that can bring a setup over.
pub(crate) fn migrators(skills: &[AgentSkill]) -> Vec<&'static str> {
    found(&MIGRATORS, skills)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    FullDiskAccess,
    ScreenRecording,
    Accessibility,
}

impl Service {
    pub const ALL: [Self; 3] = [
        Self::FullDiskAccess,
        Self::ScreenRecording,
        Self::Accessibility,
    ];

    /// What `phux server permissions` calls it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::FullDiskAccess => "full_disk_access",
            Self::ScreenRecording => "screen_recording",
            Self::Accessibility => "accessibility",
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::FullDiskAccess => "Full Disk Access",
            Self::ScreenRecording => "Screen Recording",
            Self::Accessibility => "Accessibility",
        }
    }

    pub const fn why(self) -> &'static str {
        match self {
            Self::FullDiskAccess => {
                "Lets the shells and agents in phux open files in protected folders."
            }
            Self::ScreenRecording => {
                "Lets agents in phux capture a window or the screen when you ask them to."
            }
            Self::Accessibility => {
                "Lets agents in phux read and drive other apps' controls for you."
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grant {
    Granted,
    Denied,
    NotDetermined,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Permissions {
    /// The app macOS holds responsible for the server: what to drag into a list.
    pub responsible_path: Option<String>,
    pub services: Vec<(Service, Grant)>,
}

impl Permissions {
    pub fn grant(&self, service: Service) -> Grant {
        self.services
            .iter()
            .find(|(s, _)| *s == service)
            .map_or(Grant::Unknown, |(_, g)| *g)
    }

    pub fn granted(&self) -> usize {
        Service::ALL
            .into_iter()
            .filter(|s| self.grant(*s) == Grant::Granted)
            .count()
    }

    /// The first permission still to grant, in the sheet's order.
    pub fn missing(&self) -> Option<Service> {
        Service::ALL
            .into_iter()
            .find(|s| self.grant(*s) != Grant::Granted)
    }

    /// Whether Grant… asks macOS's own prompt rather than opening Settings:
    /// the service has one, it was never asked, and the grant lands on the
    /// app running as `exe` (the one the server is charged to). The prompt
    /// adds that app to the list, so nothing needs dragging in.
    pub fn prompts_here(&self, service: Service, exe: &Path) -> bool {
        service != Service::FullDiskAccess
            && self.grant(service) == Grant::NotDetermined
            && self.responsible_path.as_deref().is_some_and(|app| {
                Path::new(app).extension().is_some_and(|ext| ext == "app") && exe.starts_with(app)
            })
    }
}

pub(crate) fn parse_permissions(bytes: &[u8]) -> Result<Permissions, String> {
    let value = json(bytes)?;
    let services = list(&value, &["permissions", "services"])
        .iter()
        .filter_map(|row| {
            let id = row["service"].as_str()?;
            let service = Service::ALL.into_iter().find(|s| s.id() == id)?;
            let grant = match row["status"].as_str() {
                Some("granted") => Grant::Granted,
                Some("denied") => Grant::Denied,
                Some("not_determined") => Grant::NotDetermined,
                _ => Grant::Unknown,
            };
            Some((service, grant))
        })
        .collect();
    Ok(Permissions {
        responsible_path: string(&value, "bundle").or_else(|| string(&value, "responsible_path")),
        services,
    })
}

/// The bundle `--open` printed: a JSON field when it printed JSON, else its
/// last line when that is a path.
pub(crate) fn parse_opened(bytes: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(bytes);
    if let Ok(value) = serde_json::from_str::<Value>(text.trim()) {
        return ["bundle_path", "bundle", "responsible_path", "path"]
            .iter()
            .find_map(|key| string(&value, key));
    }
    let line = text.lines().map(str::trim).rfind(|l| !l.is_empty())?;
    line.starts_with('/').then(|| line.to_owned())
}

/// Where `phux migrate` started its agent.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Migration {
    pub agent: Option<String>,
    pub session: Option<String>,
    /// The pane's terminal number (`@N`).
    pub pane: Option<u32>,
    /// What it found to bring over, by name.
    pub sources: Vec<String>,
}

pub(crate) fn parse_migration(bytes: &[u8]) -> Result<Migration, String> {
    let value = json(bytes)?;
    let launched = &value["launched"];
    let pane = &launched["pane"];
    let pane = pane.as_u64().map(|n| n.to_string()).or_else(|| {
        pane.as_str().map(|s| {
            s.rsplit('/')
                .next()
                .unwrap_or(s)
                .trim_start_matches('@')
                .to_owned()
        })
    });
    Ok(Migration {
        agent: string(&value, "agent"),
        session: string(launched, "session"),
        pane: pane.and_then(|p| p.parse().ok()),
        sources: list(&value, &["sources"])
            .iter()
            .filter_map(|s| {
                s.as_str().map(str::to_owned).or_else(|| {
                    ["name", "kind", "source", "path"]
                        .iter()
                        .find_map(|key| string(s, key))
                })
            })
            .collect(),
    })
}

/// A new session's name, as the CLI's default names it: the folder's base
/// name with anything a selector reserves made `-`, unique among `taken`.
pub(crate) fn session_name(folder: &Path, taken: &[String]) -> String {
    let base: String = folder
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._-".contains(c) {
                c
            } else {
                '-'
            }
        })
        .collect();
    let base = base.trim_matches(['-', '.']);
    let base = if base.is_empty() { "home" } else { base };
    // One more candidate than there are names: one of them is free.
    (1..=taken.len() + 1)
        .map(|n| match n {
            1 => base.to_owned(),
            n => format!("{base}-{n}"),
        })
        .find(|name| !taken.contains(name))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests;
