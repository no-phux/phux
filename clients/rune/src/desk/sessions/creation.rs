//! Journaled session creation and selection of its receipted session.

use std::path::Path;

use phux_client_core::rename::check_session_name;
use phux_client_runtime::Client;
use phux_protocol::wire::frame::SessionLifetime;

use crate::desk::{Desk, NoticeKind, link::SessionUncertainty};

impl Desk {
    pub fn new_session(&mut self) {
        if self.still_connecting() {
            return;
        }
        let name = self.fresh_session_name(None);
        self.create_session(name);
    }

    /// A new session whose first terminal starts in the local `folder`,
    /// named after the folder when that name is free: Finder's "New phux
    /// Session at Folder" and `AppleScript`'s `new session`. `name` wins
    /// over the folder's. The name it asked the server for, if it asked.
    pub fn session_at_folder(
        &mut self,
        folder: Option<&Path>,
        name: Option<&str>,
    ) -> Option<String> {
        if folder.is_some() && self.machines.current.is_some() {
            self.say(
                NoticeKind::Error,
                "That folder is on this Mac, and this window shows another host.",
            );
            return None;
        }
        let base = name.or_else(|| folder?.file_name()?.to_str());
        let name = self.fresh_session_name(base);
        let cwd = folder.map_or_else(|| self.focused_cwd(), |f| Some(f.display().to_string()));
        let lifetime = self.new_session_lifetime();
        self.create_session_with_lifetime(name.clone(), None, lifetime, cwd);
        Some(name)
    }

    /// Whether a new pane or session can be asked for now: not while the
    /// link is still coming up. The sidebar's footer draws its buttons
    /// dimmed until it is. A replacement client not yet heard from, the
    /// last picture held across it, is dialing too: a retry or a host
    /// switch never lights them for a frame between the old link and the
    /// new one's dial.
    pub const fn can_create(&self) -> bool {
        use phux_client_runtime::control::Status;
        let replacing =
            matches!(self.connection.status, Status::Idle) && self.link.stage.held.is_some();
        let dialing = replacing
            || matches!(
                self.connection.status,
                Status::Connecting | Status::Negotiated
            );
        self.connection.client.is_none() || !dialing
    }

    /// A name no listed session has: `base`, `base-2`, ... while `base`
    /// makes a valid name, else `rune-N`. The host's create still decides;
    /// a name taken meanwhile is its refusal.
    pub(crate) fn fresh_session_name(&mut self, base: Option<&str>) -> String {
        let taken: Vec<String> = self
            .connection
            .topology
            .iter()
            .flat_map(|t| t.sessions.iter().map(|s| s.name.clone()))
            .collect();
        let free = |name: &String| !taken.contains(name) && check_session_name(name).is_ok();
        let named = base.and_then(|base| {
            std::iter::once(base.to_owned())
                .chain((2..100).map(|n| format!("{base}-{n}")))
                .find(free)
        });
        if let Some(name) = named {
            return name;
        }
        loop {
            self.connection.sessions_seq += 1;
            let name = format!("rune-{}", self.connection.sessions_seq);
            if !taken.contains(&name) {
                break name;
            }
        }
    }

    /// Create a new session, durable unless Closing last tab closes it; a
    /// name collision is a host refusal.
    pub(in crate::desk) fn create_session(&mut self, name: String) {
        let cwd = self.focused_cwd();
        let lifetime = self.new_session_lifetime();
        self.create_session_with_lifetime(name, None, lifetime, cwd);
    }

    /// As [`Self::create_session`], its seed pane running `command` rather
    /// than the shell, and ephemeral: it ends with its last terminal.
    pub(in crate::desk) fn create_session_running(
        &mut self,
        name: String,
        command: Option<Vec<String>>,
    ) {
        let cwd = self.focused_cwd();
        self.create_session_with_lifetime(name, command, SessionLifetime::Ephemeral, cwd);
    }

    pub(in crate::desk) fn create_persistent_session_running(
        &mut self,
        name: String,
        command: Option<Vec<String>>,
    ) {
        let cwd = self.focused_cwd();
        self.create_session_with_lifetime(name, command, SessionLifetime::Persistent, cwd);
    }

    pub(in crate::desk) fn create_session_with_lifetime(
        &mut self,
        name: String,
        command: Option<Vec<String>>,
        lifetime: SessionLifetime,
        cwd: Option<String>,
    ) {
        let launch =
            phux_protocol::wire::frame::LaunchSpec::new(command.unwrap_or_default()).with_cwd(cwd);
        self.submit_session(name, lifetime, launch);
    }

    /// The bare window's session (`desk/bare.rs`): ephemeral, its one pane
    /// running `command` and born at `size`, the grid the window will give
    /// it, so its program never draws for the host's default grid first.
    /// The create's operation, when it was submitted.
    pub(in crate::desk) fn create_bare_session(
        &mut self,
        name: String,
        command: Vec<String>,
        size: Option<(u16, u16)>,
    ) -> Option<phux_protocol::ids::OperationId> {
        let launch = phux_protocol::wire::frame::LaunchSpec::new(command)
            .with_cwd(self.focused_cwd())
            .with_size(size);
        self.submit_session(name, SessionLifetime::Ephemeral, launch)
    }

    fn submit_session(
        &mut self,
        name: String,
        lifetime: SessionLifetime,
        launch: phux_protocol::wire::frame::LaunchSpec,
    ) -> Option<phux_protocol::ids::OperationId> {
        let client = self.connection.client.as_ref()?;
        let submission = client.with_control(|control| {
            control.create_session(name.clone(), lifetime, Some(Box::new(launch)))
        });
        self.select_submitted_session(name, submission)
    }

    /// The host resolves existence; the replica never decides whether to create.
    pub(in crate::desk) fn ensure_session(&mut self, name: String) {
        let launch =
            phux_protocol::wire::frame::LaunchSpec::new(Vec::new()).with_cwd(self.focused_cwd());
        let Some(client) = &self.connection.client else {
            return;
        };
        let submission = client.with_control(|control| {
            control.ensure_session(
                name.clone(),
                phux_protocol::wire::frame::SessionLifetime::Persistent,
                Some(Box::new(launch)),
            )
        });
        self.select_submitted_session(name, submission);
    }

    /// The operation the window now waits on, when the host took it.
    fn select_submitted_session(
        &mut self,
        name: String,
        submission: phux_client_runtime::control::WorkflowSubmission,
    ) -> Option<phux_protocol::ids::OperationId> {
        let submitted = match submission {
            phux_client_runtime::control::WorkflowSubmission::Journaled { operation, .. } => {
                self.link.creating = Some(operation);
                self.link.created = None;
                self.link.created_target = None;
                self.link.uncertain_session = None;
                operation
            }
            phux_client_runtime::control::WorkflowSubmission::NotQueued { reason } => {
                let why = crate::desk::outcome::not_queued_words(&reason);
                self.connection.error = Some(format!("Couldn't create session: {why}."));
                return None;
            }
            phux_client_runtime::control::WorkflowSubmission::Queued { .. } => {
                unreachable!("session creates are journaled")
            }
        };
        // Show its seed pane once the topology lists it as selected; the
        // current terminal stays until then.
        self.wait_for_session(name);
        Some(submitted)
    }

    /// Forget a selection whose receipt or committed key belongs to a retired
    /// namespace. The quick panel needs a fresh opening gesture before another
    /// automatic ensure; an ordinary launch request was already consumed.
    pub(in crate::desk) fn retire_session_creation(&mut self) -> bool {
        if self.link.creating.is_none()
            && self.link.created.is_none()
            && self.link.uncertain_session.is_none()
        {
            return false;
        }
        if self.link.uncertain_session == Some(SessionUncertainty::InterruptedQuick) {
            return false;
        }
        self.link.creating = None;
        self.link.created = None;
        self.link.created_target = None;
        self.link.uncertain_session = self
            .quick
            .as_ref()
            .map(|_| SessionUncertainty::InterruptedQuick);
        self.drop_creation_selection();
        self.bare_creation_dropped();
        self.say(NoticeKind::Error, "Session selection interrupted by a connection change. Check the server’s sessions before retrying.");
        true
    }

    fn drop_creation_selection(&mut self) {
        self.connection.pending_session = None;
        self.connection.pending_session_origin = None;
    }

    /// Reconcile only the operation this window submitted. A lost receipt stays
    /// unknown; it never schedules another create or attaches a colliding name.
    pub(in crate::desk) fn session_creation_outcome(
        &mut self,
        client: &Client,
        operation: phux_protocol::ids::OperationId,
        outcome: &phux_client_core::org_ops::OrgOutcome,
    ) -> bool {
        if self.bare_left_create(operation, outcome) {
            return true;
        }
        if self.link.creating != Some(operation) {
            return false;
        }
        self.link.creating = None;
        match outcome {
            phux_client_core::org_ops::OrgOutcome::Committed(receipt) => {
                self.link.created = receipt.session;
                self.link.created_target = None;
                self.connection.pending_session_origin = self.connection.callback_fence();
                self.bare_created(operation, receipt.session);
                if self.link.created.is_none() {
                    self.link.uncertain_session = Some(SessionUncertainty::Operation(operation));
                    self.drop_creation_selection();
                    self.connection.error =
                        Some("The session was made, but the server didn't say which one".into());
                }
                let _ = client
                    .with_control(phux_client_runtime::control::ControlPlane::refresh_topology);
                if self.link.created.is_some()
                    && let Some(live) = receipt.target.as_ref()
                {
                    self.attach_created_target(client, live);
                }
            }
            other => {
                if matches!(other, phux_client_core::org_ops::OrgOutcome::Unknown { .. }) {
                    self.link.uncertain_session = Some(SessionUncertainty::Operation(operation));
                } else if self.quick.is_some() {
                    self.link.uncertain_session = Some(SessionUncertainty::InterruptedQuick);
                }
                self.link.created = None;
                self.link.created_target = None;
                self.drop_creation_selection();
                let unknown =
                    matches!(other, phux_client_core::org_ops::OrgOutcome::Unknown { .. });
                self.bare_create_failed(operation, unknown);
                self.connection.error = Some(format!(
                    "The new session didn't finish: {}.",
                    crate::desk::outcome::outcome_words(other)
                ));
            }
        }
        true
    }

    /// Subscribe to the new session's live seed pane directly from the
    /// creation receipt so its first frame and size ride the same round trip
    /// as the topology reread.
    fn attach_created_target(
        &mut self,
        client: &Client,
        live: &phux_protocol::wire::frame::LiveTarget,
    ) {
        if !live.resource.is_local() || !self.connection.owns_client(client) {
            return;
        }
        let server = self.connection.view_server.as_deref();
        if server != Some(live.instance.as_bytes().as_slice()) {
            return;
        }
        let attached = client.with_control(|control| {
            control.status() == phux_client_runtime::control::Status::Attached
                && control.connection_epoch() == self.connection.view_epoch
                && control.server().map(|info| info.id.as_slice()) == server
        });
        if !attached {
            return;
        }
        let terminal = live.resource.clone();
        self.link.created_target = Some(terminal.clone());
        self.want(terminal.clone());
        if let Some(intent) = self.connection.view_intents.get_mut(&terminal) {
            intent.subscribe(client, &terminal);
        }
        self.fit_wanted_pane(client);
    }

    /// Clear pending session creation markers once the fast-attached seed pane
    /// is shown and the topology has already selected its session.
    pub(in crate::desk) fn settle_created_shown(&mut self, client: &Client) {
        let Some(key) = self.link.created else {
            return;
        };
        let Some(target) = self.link.created_target.as_ref() else {
            return;
        };
        if self.shown_resource() != Some(target) {
            return;
        }
        let selected = self
            .connection
            .topology
            .as_ref()
            .and_then(|topology| topology.session_keyed(&key))
            .is_some_and(|session| client.selected_session() == Some(session.id));
        if selected {
            self.connection.pending_session = None;
            self.connection.pending_session_origin = None;
            self.link.created = None;
            self.link.created_target = None;
        }
    }
}
