//! What a person said to a computer over protocol 2, for an agent there.

use phux_client::blocks::State;
use phux_client_core::blocks::{HostView, Request};
use phux_core::resource::TerminalLaunch;
use phux_core::{Attrs, SessionLifetime};

use super::changes::terminal;
use super::given::What;
use super::{Server, is_here};
use crate::desk::link::away_on_phone;

impl Server {
    /// Its sessions by name, once they are known.
    pub(crate) fn session_names(&self) -> Option<Vec<String>> {
        self.computer.records(|records| {
            let host = records.host()?;
            let lines = host.sessions().into_iter();
            let here = lines.filter(|line| is_here(host, line));
            Some(here.map(|line| line.session.name.clone()).collect())
        })
    }

    /// The same, only while it answers. What it had stays readable after that,
    /// and what is asked of it then would wait far longer than words do.
    pub(crate) fn sessions_now(&self) -> Option<Vec<String>> {
        self.is_here().then(|| self.session_names()).flatten()
    }

    /// The computers this one has linked, by name.
    pub(crate) fn linked_names(&self) -> Vec<String> {
        self.computer.records(|records| {
            let linked = records.host().into_iter().flat_map(HostView::hosts);
            linked.map(|host| host.name.clone()).collect()
        })
    }

    /// Where its programs are, as far as this phone has read: the one on the
    /// screen first.
    pub(crate) fn folders(&self) -> Vec<String> {
        let mut folders: Vec<_> = self.folder().into_iter().collect();
        self.computer.records(|records| {
            let Some(host) = records.host() else { return };
            let lines = host.sessions().into_iter();
            let here = lines.filter(|line| is_here(host, line));
            for view in here.filter_map(|line| records.session(line.session.key)) {
                let blocks = view.blocks().filter_map(|block| view.live_of(block.key));
                let status = blocks.filter_map(|live| live.status.as_ref());
                folders.extend(status.filter_map(|status| status.directory.clone()));
            }
        });
        folders
    }

    /// The folder of what is on the screen.
    pub(super) fn folder(&self) -> Option<String> {
        self.look(|view, own| {
            let live = view.live_of(own.focused(view)?)?;
            live.status.as_ref()?.directory.clone()
        })
        .flatten()
    }

    /// Why it does not answer, where that is known, in words for a person.
    pub(crate) fn why_away(&self) -> Option<String> {
        match self.computer.state() {
            State::Looking { why } => why.map(|why| away_on_phone(&why, &self.name)),
            _ => self.why_never(),
        }
    }

    /// Why it lets this phone in no more.
    pub(crate) fn why_never(&self) -> Option<String> {
        match self.computer.state() {
            State::Refused(why) => Some(why),
            _ => None,
        }
    }

    /// Start `argv` in a new session, for what the person said, and go there.
    pub(crate) fn start_agent(
        &mut self,
        session: String,
        argv: Vec<String>,
        folder: Option<String>,
        said: String,
    ) {
        let tabs = terminal(TerminalLaunch {
            argv,
            cwd: folder.map(Into::into),
            ..TerminalLaunch::default()
        });
        let (lifetime, attrs) = (SessionLifetime::Persistent, Attrs::default());
        let request = Request::create_session(session, lifetime, attrs, &tabs);
        self.make(What::Agent(said), request);
    }
}
