//! What the server takes from the person's config, and takes again when it is
//! told to read it again.

use std::sync::{Arc, Mutex, PoisonError};

use phux_config::shell::resolve_shell;
use phux_config::{
    Config, FirstSession, ForwardCfg, FromPrograms, KeepAwake, RestoreCfg, ScrollbackLimits, loader,
};
use phux_core::SessionKey;
use phux_protocol::v2::DataAt;
use phux_protocol::v2::host::Reloaded;
use phux_protocol::wire::frame::CONFIG_RELOAD_KEY;

use tokio::signal::unix::{SignalKind, signal};
use tokio_util::sync::CancellationToken;

use super::client::Client;
use super::host::{Host, Server};
use crate::keep_awake;
use crate::runtime::ConfigSections;
use crate::state::ApprovalLimits;

/// What the server goes by. What already runs keeps what it was started with.
#[derive(Debug, Clone)]
pub struct Settings {
    /// What runs in a terminal that was opened with nothing to run.
    pub shell: String,
    /// What a new terminal is called in `TERM`, or `auto`.
    pub(super) term: String,
    /// The first session, for a client that leaves it to the server.
    pub(super) first: FirstSession,
    /// When the computer is kept awake, until a client says otherwise.
    pub(super) awake: KeepAwake,
    /// Which ports of this computer clients may reach, and whether programs here
    /// may use the ssh keys of a client that offers them. The latter only counts
    /// when the server starts.
    pub(super) forward: ForwardCfg,
    /// Whether what a program notifies of (OSC 9 and 777) is for the person.
    pub(super) notes: bool,
    /// How much may wait until the owner approves it, and how long.
    pub(super) approvals: ApprovalLimits,
    /// How much a terminal keeps of what it showed.
    pub(super) history: ScrollbackLimits,
    /// Most bytes of records in one agent's session.
    pub(super) agent_log: usize,
    /// Which programs are started again after the server ended, and how.
    pub(super) restore: RestoreCfg,
    sections: ConfigSections,
}

impl Settings {
    /// What `config` says, for a server that can't read it again.
    #[must_use]
    pub fn fixed(config: &Config) -> Self {
        Self {
            shell: resolve_shell(config.defaults.shell.as_deref()),
            term: config.defaults.term.clone(),
            first: FirstSession::of(&config.defaults),
            awake: config.defaults.keep_awake,
            forward: config.forward.clone(),
            notes: config.notifications.from_programs == FromPrograms::Notes,
            approvals: ApprovalLimits::of(&config.defaults),
            history: config.defaults.scrollback_limits(),
            agent_log: usize::try_from(config.defaults.agent_log_bytes).unwrap_or(usize::MAX),
            restore: config.restore.clone(),
            sections: ConfigSections::default(),
        }
    }

    /// What `config` says, which the person's files said just now.
    #[must_use]
    pub fn of(config: &Config) -> Self {
        let read = || loader::load().map_err(|why| why.to_string());
        Self {
            sections: ConfigSections::new(config, read),
            ..Self::fixed(config)
        }
    }
}

/// The settings that count now. Every clone is the same one.
#[derive(Debug, Clone)]
pub(super) struct Current(Arc<Mutex<Settings>>);

impl Current {
    pub(super) fn new(settings: Settings) -> Self {
        Self(Arc::new(Mutex::new(settings)))
    }

    pub(super) fn now(&self) -> Settings {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(super) fn take(&self, settings: Settings) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = settings;
    }
}

/// Read them again whenever the terminal that it was started from is closed, or
/// a script asks with `kill -HUP`. Without this either would end the server.
pub(super) fn at_hang_up(host: Host, stop: CancellationToken) -> std::io::Result<()> {
    let mut hangs_up = signal(SignalKind::hangup())?;
    tokio::task::spawn_local(stop.run_until_cancelled_owned(async move {
        while hangs_up.recv().await.is_some() {
            match reload(&host).await {
                Ok(read) => tracing::info!(changed = ?read.changed, "read the config again"),
                Err(why) => tracing::warn!(%why, "the config stays as it was"),
            }
        }
    }));
    Ok(())
}

/// Read the person's files again, and have the owner's clients do so too. While
/// they are wrong nothing changes, but of the linked computers a list that is
/// right is followed.
pub(super) async fn reload(host: &Host) -> Result<Reloaded, String> {
    let settings = host.with(|server, _| server.settings.clone());
    let mut sections = settings.now().sections;
    let again = sections.clone();
    let read = tokio::task::spawn_blocking(move || again.reread()).await;
    let read = read.map_err(|why| why.to_string())?;
    let read = read.unwrap_or_else(|| Err("this server follows no file".to_owned()))?;

    let links = host.with(|server, _| server.links.clone());
    links.map_or(Ok(()), |links| links.follow())?;
    let answer = Reloaded {
        changed: read.changed.clone(),
        waiting: read.waiting.clone(),
    };
    let next = Settings::fixed(&read.config);
    sections.commit(read);
    settings.take(Settings { sections, ..next });
    host.with(|server, now| {
        if let Some(plugins) = &server.plugins {
            plugins.scripts.request_reload();
        }
        let (key, revision) = (CONFIG_RELOAD_KEY.to_owned(), now.as_millis());
        let here = DataAt::Host;
        let news = server.live.data(&server.known, here, key, Some(revision));
        server.announce_to(&news, |_| true);
    });
    keep_awake::nudge();
    Ok(answer)
}

impl Server {
    /// The session called `name`, or the one for whoever names none. When the
    /// config has one for that and it is not there, there is none: the client
    /// asks for it to be made.
    pub(super) fn meant(&self, one: &Client, name: &str) -> Option<SessionKey> {
        let always = self.always(one).filter(|_| name.is_empty());
        let name = always.as_deref().unwrap_or(name);
        self.moment()
            .meant(name, &one.viewer(), &self.shown_to(one))
    }

    /// What the config calls the session for whoever names none. Who does not
    /// see everything hears of it only when they see that session, and else is
    /// treated as if the config had none.
    pub(super) fn always(&self, one: &Client) -> Option<String> {
        let name = self.settings.now().first.always?;
        let viewer = one.viewer();
        let sees = viewer.sees_all() || self.moment().meant(&name, &viewer, &[]).is_some();
        sees.then_some(name)
    }
}
