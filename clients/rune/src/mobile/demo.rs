//! The demo host: "Look around first", before any computer is paired.
//!
//! Canned frames are fed once to an embedded client, as the tests' fixture
//! server feeds them, and canned agent reports to the window. An embedded
//! client has no driver, and [`State::demo`] keeps the window from dialing,
//! so nothing here reaches the network or the saved computers. What the
//! window sends goes nowhere; an answer only marks its question answered.

use std::sync::Arc;

use phux_client_runtime::control::{ControlOptions, ControlPlane, Event, PredictionStyle};
use phux_client_runtime::{Client, Runtime, Target};
use phux_protocol::PROTOCOL_VERSION;
use phux_protocol::caps::{
    BootstrapLimits, BootstrapProfile, BootstrapStreamProfile, ServerCapabilities,
    ServerFeatureExt, ServerFeatureExtSet,
};
use phux_protocol::ids::{
    AuthorityId, BootstrapId, ClientId, ResourceId, Revision, SessionId, SessionKey, StreamId,
    WindowId,
};
use phux_protocol::wire::frame::{
    AttachTarget, Command, CommandResult, CommandValue, ErrorCode, FrameKind, OrganizationPage,
    SessionRecord,
};
use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot, WindowInfo};

use super::{HostKind, State, with_host};

/// What the host opens in place of a computer's endpoint: the iOS host
/// passes it as the configuration's `endpoint`, the Android shell keeps
/// it as the open computer's.
pub const ENDPOINT: &str = "phux-demo:";

/// What an action that needs a real computer says.
pub(crate) const PAIR: &str = "Pair a computer to do this";
/// Why the demo refused it, as the end of the window's own sentence
/// ("The new session didn't finish: …").
const REFUSED: &str = "this is a demo; pair a computer first";

/// What the top bar names the computer.
const NAME: &str = "Demo";
const SIZE: (u16, u16) = (44, 24);

/// The question the first agent asks, and what answers it.
const QUESTION: &str = "Run migration 0042 on staging?";
const ANSWERS: [&str; 2] = ["Yes, run it", "Not yet"];

/// One pane: its session, its title, its agent's name, kind and state, and
/// what its screen shows.
struct Pane {
    session: &'static str,
    title: &'static str,
    agent: (&'static str, &'static str, &'static str),
    screen: &'static str,
}

const PANES: [Pane; 3] = [
    Pane {
        session: "checkout-api",
        title: "rate limiting",
        agent: ("Claude Code", "claude", "blocked"),
        screen: "\x1b[1;38;5;208m✻\x1b[0m Welcome to \x1b[1mClaude Code\x1b[0m\r\n\r\n\
\x1b[2m> \x1b[0madd rate limiting to /checkout\r\n\r\n\
\x1b[38;5;245m⏺\x1b[0m Read \x1b[1msrc/routes/checkout.ts\x1b[0m\r\n\
\x1b[38;5;245m⏺\x1b[0m Wrote \x1b[1msrc/middleware/limit.ts\x1b[0m\r\n\
\x1b[38;5;245m⏺\x1b[0m Ran \x1b[1mnpm test\x1b[0m\r\n\
\x20\x20\x1b[32m✓ 48 passed\x1b[0m\r\n\r\n\
\x1b[38;5;245m⏺\x1b[0m The limiter keeps its counts in\r\n\
\x20\x20Redis. Migration 0042 adds the key.\r\n\r\n\
\x1b[38;5;214m?\x1b[0m Run migration 0042 on staging? \x1b[2m(y/n)\x1b[0m ",
    },
    Pane {
        session: "web",
        title: "flaky login test",
        agent: ("Codex", "codex", "done"),
        screen: "\x1b[1m>_ OpenAI Codex\x1b[0m\r\n\r\n\
\x1b[2m› \x1b[0mfix the flaky login test\r\n\r\n\
\x1b[36m•\x1b[0m Found a race in \x1b[1mauth.spec.ts\x1b[0m: the\r\n\
\x20\x20test clicked before the form loaded.\r\n\
\x1b[36m•\x1b[0m Now it waits for the form.\r\n\
\x1b[36m•\x1b[0m Ran \x1b[1mpnpm test:e2e\x1b[0m\r\n\
\x20\x20\x1b[32m214 passed\x1b[0m (1m 52s)\r\n\r\n\
Done. 1 file changed, \x1b[32m+6\x1b[0m \x1b[31m-2\x1b[0m\r\n\r\n\
\x1b[2m› \x1b[0m",
    },
    Pane {
        session: "docs",
        title: "getting started",
        agent: ("Claude Code", "claude", "working"),
        screen: "\x1b[1;38;5;208m✻\x1b[0m Welcome to \x1b[1mClaude Code\x1b[0m\r\n\r\n\
\x1b[2m> \x1b[0mwrite the getting started guide\r\n\r\n\
\x1b[38;5;245m⏺\x1b[0m Read \x1b[1mdocs/install.md\x1b[0m\r\n\
\x1b[38;5;245m⏺\x1b[0m Read \x1b[1mdocs/config.md\x1b[0m\r\n\
\x1b[38;5;245m⏺\x1b[0m Writing \x1b[1mdocs/getting-started.md\x1b[0m\r\n\r\n\
\x1b[38;5;208m✶\x1b[0m Drafting… \x1b[2m(38s · esc to interrupt)\x1b[0m",
    },
];

/// The demo window for `host`: a stand-in target it never dials.
pub(crate) fn state(host: HostKind) -> State {
    open(with_host(Target::uds("/nonexistent"), None, host))
}

/// `desk`, a phone window, opened on the demo: its client attached to the
/// canned sessions, its agents reporting.
pub(crate) fn open(mut desk: State) -> State {
    let client = Arc::new(seed());
    desk.machines.current = Some(NAME.to_owned());
    if let Some(native) = desk.native.as_mut() {
        native.demo = true;
    }
    desk.connection.status = client.status();
    desk.connection.topology = client.topology();
    desk.connection.client = Some(client);
    for (n, pane) in (1..).zip(&PANES) {
        let (name, kind, state) = pane.agent;
        let record = serde_json::json!({"name": name, "kind": kind, "state": state});
        let event = Event::AgentMetadata {
            terminal_id: ResourceId::local(n),
            value: serde_json::to_vec(&record).ok(),
        };
        desk.activities.apply(&event, &[]);
    }
    let asked = Event::AgentAsked {
        terminal_id: ResourceId::local(1),
        question_id: "demo".to_owned(),
        text: QUESTION.to_owned(),
        suggestions: ANSWERS.map(str::to_owned).to_vec(),
        waiting_seconds: Some(40),
        resource: None,
    };
    desk.activities.apply(&asked, &[]);
    desk
}

/// An embedded client that heard the demo server's hello, attach and every
/// terminal's screen.
fn seed() -> Client {
    let client = Runtime::embedded(ControlOptions {
        client_name: "phux-demo".to_owned(),
        viewport: SIZE,
        attach: Some(AttachTarget::ByName(PANES[0].session.to_owned())),
        prediction_style: PredictionStyle::Plain,
        ..ControlOptions::default()
    });
    client.with_control(ControlPlane::connection_opened);
    let _ = client.take_outbound();
    feed(
        &client,
        FrameKind::HelloOk {
            protocol_major: PROTOCOL_VERSION.major,
            protocol_minor: PROTOCOL_VERSION.minor,
            protocol_patch: PROTOCOL_VERSION.patch,
            // Organized, as a current server is: creates are sent, and so
            // answered, rather than refused in the client.
            server_caps: ServerCapabilities::new()
                .with_features_ext(ServerFeatureExtSet::with(&[ServerFeatureExt::Organization])),
            server_id: vec![0xD0; 16],
            selected_profile: Some(BootstrapProfile::SynthesizedVtRaw),
            bootstrap_limits: BootstrapLimits::default(),
        },
    );
    let mut queued = sent(&client);
    organization(&client, &queued);
    queued.extend(sent(&client));
    let attach_id = queued.into_iter().find_map(|frame| match frame {
        FrameKind::Attach { attach_id, .. } => Some(attach_id),
        _ => None,
    });
    let Some(attach_id) = attach_id else {
        return client;
    };
    let (cols, rows) = SIZE;
    let mut snapshot =
        SessionSnapshot::new(SessionId::new(1), WindowId::new(1), ResourceId::local(1));
    for (n, pane) in (1..).zip(&PANES) {
        let id = ResourceId::local(n);
        snapshot
            .sessions
            .push(SessionInfo::new(SessionId::new(n), pane.session));
        snapshot.windows.push(
            WindowInfo::new(WindowId::new(n), SessionId::new(n), "shell")
                .with_active_resource(Some(id.clone())),
        );
        snapshot.resources.push(
            ResourceInfo::new(id, WindowId::new(n), cols, rows)
                .with_session(Some(SessionId::new(n)))
                .with_title(Some(pane.title.to_owned()))
                .with_cwd(Some(format!("~/{}", pane.session))),
        );
    }
    feed(
        &client,
        FrameKind::Attached {
            attach_id,
            snapshot,
            initial_client_id: ClientId::new(1),
        },
    );
    for (n, pane) in (1..).zip(&PANES) {
        bootstrap(&client, n, pane.screen);
    }
    feed(&client, FrameKind::AttachReady { attach_id });
    let _ = client.take_outbound();
    client
}

/// Answer the organization seed in `queued`: each session live under a
/// key of its own.
fn organization(client: &Client, queued: &[FrameKind]) {
    let request_id = queued.iter().find_map(|frame| match frame {
        FrameKind::Command {
            request_id,
            command: Command::GetOrganization { .. },
        } => Some(*request_id),
        _ => None,
    });
    let (Some(request_id), Some(authority)) = (request_id, AuthorityId::new([0xD0; 16])) else {
        return;
    };
    let records = (1..)
        .zip(&PANES)
        .filter_map(|(n, pane): (u8, _)| {
            let key = SessionKey::new([n; 16])?;
            let record = SessionRecord::new(key, pane.session.to_owned(), Revision::new(1));
            Some(record.with_live(Some(SessionId::new(n.into()))))
        })
        .collect();
    let page = OrganizationPage::new(authority, Revision::new(1), 0).with_sessions(records);
    feed(
        client,
        FrameKind::CommandResult {
            request_id,
            result: CommandResult::OkWith(CommandValue::OrganizationPage(Box::new(page))),
        },
    );
}

/// Terminal `n`'s whole screen: begin, one chunk of `screen`, ready.
fn bootstrap(client: &Client, n: u32, screen: &'static str) {
    let terminal_id = ResourceId::local(n);
    let (Some(stream_id), Some(bootstrap_id)) =
        (StreamId::new(n.into()), BootstrapId::new(n.into()))
    else {
        return;
    };
    let (cols, rows) = SIZE;
    feed(
        client,
        FrameKind::BootstrapBegin {
            terminal_id: terminal_id.clone(),
            stream_id,
            bootstrap_id,
            profile: BootstrapStreamProfile::SynthesizedVtRaw,
            cols,
            rows,
            base_seq: 0,
        },
    );
    feed(
        client,
        FrameKind::BootstrapChunk {
            terminal_id: terminal_id.clone(),
            stream_id,
            bootstrap_id,
            chunk_seq: 0,
            payload: screen.as_bytes().into(),
        },
    );
    feed(
        client,
        FrameKind::BootstrapReady {
            terminal_id,
            stream_id,
            bootstrap_id,
            history_cursor: None,
        },
    );
}

/// Canned frames are well formed; one the runtime refused would only leave
/// the demo emptier.
fn feed(client: &Client, frame: FrameKind) {
    let _ = client.feed(frame);
}

fn sent(client: &Client) -> Vec<FrameKind> {
    (client.take_outbound().iter())
        .filter_map(|bytes| FrameKind::decode(bytes).ok().map(|(frame, _)| frame))
        .collect()
}

impl State {
    /// Whether this window is the demo host, "Look around first".
    #[must_use]
    pub fn demo(&self) -> bool {
        self.native.as_ref().is_some_and(|native| native.demo)
    }

    /// Before the poll reads the client: answer what the window sent, and
    /// settle an answer to the question, which no agent here can take. Its
    /// delivery, refused in the client, then finds nothing left to report.
    pub(crate) fn demo_settle(&mut self) -> bool {
        if !self.demo() {
            return false;
        }
        self.demo_refuse();
        if self.inbox.answers.is_empty() {
            return false;
        }
        let answering: Vec<ResourceId> = (self.connection.topology.iter())
            .flat_map(|topology| &topology.panes)
            .map(|pane| pane.terminal_id.clone())
            .filter(|terminal| self.answering(terminal))
            .collect();
        self.inbox.answers.clear();
        for terminal in &answering {
            self.demo_answer(terminal);
        }
        true
    }

    /// The demo has no agent to deliver to: an answer marks its question
    /// answered and the agent back at work.
    fn demo_answer(&mut self, terminal: &ResourceId) {
        let (name, kind, _) = PANES[0].agent;
        let record = serde_json::json!({"name": name, "kind": kind, "state": "working"});
        let events = [
            Event::AgentAskedState {
                terminal_id: terminal.clone(),
                asked: false,
            },
            Event::AgentMetadata {
                terminal_id: terminal.clone(),
                value: serde_json::to_vec(&record).ok(),
            },
        ];
        for event in &events {
            self.activities.apply(event, &[]);
        }
        // The agent takes it on its prompt.
        let (Some(client), Some(stream_id), Some(bootstrap_id)) = (
            self.connection.client.as_ref(),
            terminal.local_id().and_then(|n| StreamId::new(n.into())),
            terminal.local_id().and_then(|n| BootstrapId::new(n.into())),
        ) else {
            return;
        };
        let echo = "\r\n\r\n\x1b[38;5;245m⏺\x1b[0m Got it. Carrying on.\r\n";
        feed(
            client,
            FrameKind::ResourceOutput {
                terminal_id: terminal.clone(),
                stream_id,
                bootstrap_id,
                seq: 1,
                bytes: echo.as_bytes().into(),
            },
        );
    }

    /// What the window sent since, which no server reads. Every command is
    /// answered at once, so nothing waits on the demo: opening a pane's
    /// stream succeeds, anything else is refused. A refused action, or
    /// typing, says so, with the way to a real computer.
    fn demo_refuse(&mut self) {
        let Some(client) = self.connection.client.clone().filter(|_| self.demo()) else {
            return;
        };
        let mut refused = false;
        for frame in sent(&client) {
            match frame {
                FrameKind::Command {
                    request_id,
                    command,
                } => {
                    let result = refusal(&command);
                    refused |= !matches!(result, CommandResult::Ok);
                    feed(&client, FrameKind::CommandResult { request_id, result });
                }
                FrameKind::InputKey { .. } | FrameKind::InputPaste { .. } => refused = true,
                _ => {}
            }
        }
        // Once while it shows: typing on doesn't stack it.
        let showing = self
            .notice
            .as_ref()
            .is_some_and(|notice| notice.text == PAIR);
        if refused && !showing {
            self.offer(PAIR, "Pair", Self::toggle_machines);
        }
    }
}

/// The demo server's answer to `command`: a pane's stream opens, as it
/// is already here; anything else is refused.
fn refusal(command: &Command) -> CommandResult {
    match command {
        Command::AttachResource { .. } | Command::DetachResource { .. } => CommandResult::Ok,
        _ => CommandResult::error(ErrorCode::Unavailable, REFUSED),
    }
}

#[cfg(test)]
mod tests;
