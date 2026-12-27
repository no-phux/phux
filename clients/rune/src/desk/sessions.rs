//! Choosing what is on screen across sessions: show a terminal, make a
//! terminal or session, step through them.

use crate::num;
use phux_client_runtime::control::{
    ControlOptions, ControlPlane, PredictionStyle, SessionDescriptor, SessionRecovery,
    SpawnRequest, Status, Topology, WorkflowSubmission,
};
use phux_client_runtime::{Client, ClientOptions, Runtime, Target};
use phux_protocol::ids::{ResourceId, SessionKey};
use phux_protocol::input::focus::FocusEvent;
use phux_protocol::wire::frame::RolePolicy;
use rune::Tx;

use super::Desk;

mod creation;
#[cfg(feature = "opencode-view")]
mod launch;
mod restore;

/// What a new pane or session asked for while the link is still coming up
/// says, instead of nothing.
pub(crate) const CONNECTING: &str = "Connecting… Try again once the window is connected.";

impl Desk {
    pub(super) fn wait_for_session(&mut self, name: String) {
        self.close_find();
        self.connection.view_choice += 1;
        self.connection.pending_session_origin = self.connection.callback_fence();
        self.connection.pending_session = Some(name);
        self.connection.wanted = None;
    }

    pub fn show(&mut self, terminal: &ResourceId, session_name: &str) {
        // Choosing a pane is where the user is going: a page a child was
        // opened from does not come back over it.
        if let Some(phone) = &mut self.phone {
            phone.return_to = None;
        }
        self.phone_unpark();
        self.link.creating = None;
        self.link.created = None;
        self.link.created_target = None;
        self.link.uncertain_session = None;
        let Some(client) = self.connection.client.clone() else {
            return;
        };
        self.drop_dead_views(&client);
        self.connection.pending_session = None;
        self.connection.pending_session_origin = None;
        self.forget_failed_switch();
        self.selection_moves(terminal);
        self.want(terminal.clone());
        if terminal.host().is_none()
            && !session_name.is_empty()
            && let Some(intent) = self.connection.view_intents.get(terminal)
        {
            intent.select_terminal_session(&client, terminal);
        }
        self.open_wanted(&client);
    }

    /// The selected session's terminals a server restart ended, which
    /// `phux restore` would relaunch: the keys to relaunch them by.
    pub fn ended_by_restart(&self) -> Vec<phux_protocol::ids::ResourceKey> {
        use phux_protocol::ResourceKind;
        let Some(client) = &self.connection.client else {
            return Vec::new();
        };
        let Some(key) = self.selected_entry(client).and_then(|s| s.key) else {
            return Vec::new();
        };
        client
            .organization()
            .members(&key)
            .filter(|r| r.kind == ResourceKind::Terminal && r.live.is_none())
            .filter(|r| r.ended_by_restart())
            .map(|r| r.key)
            .collect()
    }

    /// The topology entry of the session on screen ([`Self::displayed_session`]).
    pub(super) fn selected_entry(&self, client: &Client) -> Option<&SessionDescriptor> {
        let id = self.displayed_in(client.selected_session()?);
        self.connection.topology.as_ref()?.session(id)
    }

    /// The session on screen: the shown pane's, else the selected one while
    /// nothing is shown. The connection selects a session as soon as a
    /// switch asks for its stream; the header, the title bar, the window
    /// title and the keyboard all follow the grid instead, so they change
    /// together, in the frame the new grid lands. A connection with no
    /// session selected (between transports) names none.
    pub fn displayed_session(&self) -> Option<u32> {
        let selected = self.connection.client.as_ref()?.selected_session()?;
        Some(self.displayed_in(selected))
    }

    /// The shown pane's session while the topology lists it, else `selected`.
    fn displayed_in(&self, selected: u32) -> u32 {
        let topology = self.connection.topology.as_ref();
        self.shown_session()
            .filter(|id| topology.is_some_and(|t| t.session(*id).is_some()))
            .unwrap_or(selected)
    }

    pub(super) fn shown_session(&self) -> Option<u32> {
        let shown = self.connection.shown.as_ref()?;
        super::view_intent::resource_session(self.connection.topology.as_ref()?, &shown.resource)
    }

    /// The selected session's key, once the server has keyed it.
    pub(super) fn selected_key(&self) -> Option<SessionKey> {
        self.selected_entry(self.connection.client.as_ref()?)?.key
    }

    pub fn selected_session_name(&self) -> Option<String> {
        let client = self.connection.client.as_ref()?;
        Some(self.selected_entry(client)?.name.clone())
    }

    pub fn new_terminal(&mut self) {
        if self.still_connecting() {
            return;
        }
        self.new_terminal_at(self.focused_cwd());
    }

    /// A new terminal in the session keyed `key`, whether or not it is the
    /// selected one: a sidebar header's ⊕. A key no longer in the topology
    /// (the session ended under a memoized header) spawns nothing.
    pub fn new_terminal_in_session(&mut self, key: SessionKey) {
        if self.still_connecting() {
            return;
        }
        let Some(client) = self.connection.client.clone() else {
            return;
        };
        let topology = self.connection.topology.as_ref();
        let Some(id) = topology.and_then(|t| t.session_keyed(&key)).map(|s| s.id) else {
            return;
        };
        self.spawn_into(&client, Some(id), None, None);
    }

    pub(super) fn new_terminal_at(&mut self, cwd: Option<String>) {
        self.new_terminal_running(cwd, None);
    }

    /// A terminal in the selected session running `command` (`None`: the
    /// shell).
    pub(super) fn new_terminal_running(
        &mut self,
        cwd: Option<String>,
        command: Option<Vec<String>>,
    ) {
        let Some(client) = self.connection.client.clone() else {
            return;
        };
        let session_id = client.selected_session();
        self.spawn_into(&client, session_id, cwd, command);
    }

    /// Whether the link is still coming up, said rather than a click
    /// dropped quietly.
    pub(super) fn still_connecting(&mut self) -> bool {
        let connecting = !self.can_create();
        if connecting {
            self.say(super::NoticeKind::Info, CONNECTING);
        }
        connecting
    }

    /// A terminal spawned into `session_id` (`None`: the attached one).
    fn spawn_into(
        &mut self,
        client: &Client,
        session_id: Option<u32>,
        cwd: Option<String>,
        command: Option<Vec<String>>,
    ) {
        self.spawn_tab(
            client,
            SpawnRequest {
                command,
                cwd,
                env: None,
                session_id,
                initial_size: self.tab_spawn_size(),
            },
        );
    }

    /// Platform-local pending-selection projection of canonical acceptance.
    pub(super) fn spawn_request(&mut self, client: &Client, request: SpawnRequest) -> Option<u32> {
        self.spawn_on(client, request, None)
    }

    pub(super) fn spawn_on(
        &mut self,
        client: &Client,
        request: SpawnRequest,
        host: Option<phux_protocol::ids::SatelliteHost>,
    ) -> Option<u32> {
        self.submit_on(client, |control| match host {
            Some(host) => control.submit_satellite_spawn(host, request),
            None => control.submit_spawn(request),
        })
    }

    /// `submit`, only to the server this window is showing.
    pub(super) fn submit_on(
        &mut self,
        client: &Client,
        submit: impl FnOnce(&mut ControlPlane) -> WorkflowSubmission,
    ) -> Option<u32> {
        let server = self.connection.view_server.as_deref();
        let submission = client.with_control(|control| {
            (control.connection_epoch() == self.connection.view_epoch
                && control.server().map(|info| info.id.as_slice()) == server)
                .then(|| submit(control))
        });
        let Some(submission) = submission else {
            self.connection.error =
                Some("The new pane was cancelled: the server changed meanwhile.".to_owned());
            return None;
        };
        self.accept_spawn(submission)
    }

    pub(super) fn accept_spawn(
        &mut self,
        submission: phux_client_runtime::control::WorkflowSubmission,
    ) -> Option<u32> {
        use phux_client_runtime::control::WorkflowSubmission;
        match submission {
            WorkflowSubmission::Queued { request_id }
            | WorkflowSubmission::Journaled {
                request_id: Some(request_id),
                ..
            } => {
                self.connection.view_choice += 1;
                if let Some(client) = self.connection.client.as_ref() {
                    self.connection.spawn_servers.insert(
                        request_id,
                        super::connection::SpawnOrigin::new(
                            client,
                            self.connection.view_server.clone(),
                            self.connection.view_epoch,
                            self.connection.view_choice,
                        ),
                    );
                }
                Some(request_id)
            }
            WorkflowSubmission::NotQueued { reason } => {
                let why = crate::desk::outcome::not_queued_words(&reason);
                self.connection.error = Some(format!("The new pane didn't start: {why}."));
                None
            }
            WorkflowSubmission::Journaled {
                request_id: None, ..
            } => unreachable!("spawn retains a request id"),
        }
    }

    /// Where the focused terminal is, for what starts beside it. A pane
    /// that hasn't said yet (the split made a moment ago) defers to the
    /// panes around it.
    pub(super) fn focused_cwd(&self) -> Option<String> {
        let shown = self.connection.shown.as_ref()?;
        let topology = self.connection.topology.as_ref()?;
        let cwd = |id: &ResourceId| {
            let cwd = topology.pane(id)?.cwd.clone();
            cwd.filter(|cwd| !cwd.is_empty())
        };
        cwd(self.layout_owner(&shown.resource)).or_else(|| {
            self.on_screen()
                .iter()
                .filter(|id| id.host() == shown.resource.host())
                .find_map(cwd)
        })
    }

    /// `UIKit` can stop delivering frames immediately after focus is lost.
    /// Flush just the reports that would otherwise wait for the next poll.
    pub(crate) fn publish_native_focus_loss(&mut self) {
        if let Some(client) = self.connection.client.clone() {
            self.sync_focus(&client);
            self.report_in_view(&client);
        }
    }

    /// The focus a terminal hears about (DEC 1004) is also what admits its
    /// OSC 52 writes, so it follows the keyboard and is said again on a new
    /// connection. True when this should be tried again shortly: an attached
    /// terminal can come ready without news, while a connection that is down
    /// wakes the window itself when it returns.
    pub(super) fn sync_focus(&mut self, client: &Client) -> bool {
        let now = self
            .keyboard()
            .filter(|(_, view)| self.focused && view.is_some());
        let now = now.map(|(terminal, _)| terminal.clone());
        if self.connection.focus_told == now {
            return false;
        }
        if let Some(old) = self.connection.focus_told.take() {
            let _ = client.with_control(|control| control.send_focus(&old, FocusEvent::Lost));
        }
        let Some(new) = now else { return false };
        if client.with_control(|control| control.send_focus(&new, FocusEvent::Gained)) {
            self.connection.focus_told = Some(new);
            self.reclaim_fits();
            return false;
        }
        self.connection.status == Status::Attached
    }

    /// Step through everything this window can show, every session's.
    pub fn cycle(&mut self, step: isize) {
        let all = self.addressable();
        if all.is_empty() {
            return;
        }
        // Repeated shortcuts advance from the last choice even while the
        // server is still sending the first grid.
        let current = self
            .selection_target()
            .and_then(|target| all.iter().position(|r| &r.id == target))
            .unwrap_or(0);
        let next = num::stepped(current, step, all.len());
        let next = all[next].clone();
        self.show(&next.id, &next.session);
    }

    /// Step through the shown session's terminals, tab by tab in pane order.
    pub fn cycle_in_session(&mut self, step: isize) {
        let all: Vec<ResourceId> = self
            .connection
            .tabs
            .list
            .iter()
            .flat_map(|t| t.resources.clone())
            .collect();
        let Some(session) = self.selected_session_name().filter(|_| !all.is_empty()) else {
            return;
        };
        let position = |owner: &ResourceId| all.iter().position(|id| id == owner);
        let current = self
            .selection_target()
            .and_then(|target| position(self.layout_owner(target)))
            // A switch to another session is outside the shown tabs.
            .or_else(|| self.shown_layout_owner().and_then(position))
            .unwrap_or(0);
        let next = all[num::stepped(current, step, all.len())].clone();
        self.show(&next, &session);
    }

    /// Step through the sessions in the sidebar's order.
    pub fn step_session(&mut self, step: isize) {
        let names: Vec<String> = self
            .ordered_sessions()
            .iter()
            .map(|s| s.name.clone())
            .collect();
        if names.is_empty() {
            return;
        }
        // Stepping again before a switch lands goes on from where it is
        // going, not from what is still on screen.
        let pending = self.pending_switch().and_then(|(session, _)| {
            let topology = self.connection.topology.as_ref()?;
            Some(topology.session(session)?.name.clone())
        });
        let current = pending
            .or_else(|| self.selected_session_name())
            .and_then(|name| names.iter().position(|n| *n == name))
            .unwrap_or(0);
        self.show_session(&names[num::stepped(current, step, names.len())]);
    }

    /// The window title: the focused resource's label and its session, set
    /// only when it changes.
    pub fn window_title(&self) -> &str {
        &self.window_title
    }

    /// What the window title names: the shown pane's label and its session.
    pub fn shown_place(&self) -> Option<(String, String)> {
        let shown = self.connection.shown.as_ref()?;
        let r = self.addressable_of(&shown.resource)?;
        Some((r.label, r.session))
    }

    pub(super) fn title(&mut self, tx: &mut Tx) {
        let title = self.shown_place().map_or_else(
            || "phux".to_owned(),
            |(label, session)| format!("{label} — {session}"),
        );
        if self.window_title != title {
            tx.set_title(title.clone());
            self.window_title = title;
        }
    }

    /// Offer the pane in front to the person's phone. Only the window in
    /// front speaks: another window's poll must not withdraw its offer.
    pub(super) fn handoff(&self) {
        if !self.focused {
            return;
        }
        let machine = self.machines.current.as_deref();
        crate::handoff::offer(
            self.connection
                .shown
                .as_ref()
                .map(|shown| crate::handoff::payload(machine, &shown.resource)),
        );
    }

    /// Pause or resume native timers at the lifecycle event, not the last frame.
    pub(crate) fn native_focus_changed(&mut self, focused: bool, tx: &Tx) {
        self.clock = self.clock.max(tx.clock());
        self.focus_changed(focused);
    }

    pub fn focus_changed(&mut self, focused: bool) {
        if focused && !self.focused && self.phone.is_none() {
            self.refresh_pins();
        }
        self.place_focus_changed(focused);
        self.focused = focused;
        // Let go before another app takes the keyboard, not at the next poll.
        self.sync_secure_input();
        self.chief.disarm();
        if !focused {
            crate::handoff::offer(None);
        }
        // A phone app out of the foreground is off screen; a desktop window
        // that lost focus still shows its toasts.
        if self.native.is_some() {
            self.toasts_shown(focused);
        }
        // Back at the window: what's on screen has now been seen, and a
        // laptop's socket may have died while it was away.
        if focused {
            self.see_visible_panes();
            self.hurry_link();
            self.recheck_pairing();
            // Back from System Settings, maybe having approved Open at login.
            self.settings_ui.login.lapse();
        }
        self.generation += 1;
    }
}

/// The pane to show in `session`: the server's focus when it's there.
/// Never one `held` for Undo: it still runs, but it is closed.
pub(super) fn default_pane(
    topology: &Topology,
    session: u32,
    held: impl Fn(&ResourceId) -> bool,
) -> Option<ResourceId> {
    let panes =
        || (topology.panes.iter()).filter(|p| p.session_id == session && !held(&p.terminal_id));
    let focused = &topology.focused_pane;
    panes()
        .find(|p| &p.terminal_id == focused)
        .or_else(|| panes().find(|p| p.is_focused))
        .or_else(|| panes().next())
        .map(|p| p.terminal_id.clone())
}

/// Lines of history each terminal keeps on hand and asks the server for.
const SCROLLBACK_LINES: u32 = 16_384;

/// Dials on the runtime's thread: a machine that's away shows as connecting.
/// With no attach the connection only reads the inventory, on this one and
/// on every reconnect, until `settle_home` selects a session.
pub(super) fn connect(target: Target, flood_screens: bool) -> Result<Client, String> {
    Runtime::connect(
        target,
        ClientOptions {
            control: ControlOptions {
                client_name: "phux-rune".to_owned(),
                viewport: (0, 0),
                attach: None,
                session_recovery: SessionRecovery::CallerValidated,
                attach_role: Some(RolePolicy::PRIMARY),
                scrollback_lines: SCROLLBACK_LINES,
                // Typed text shows as typed, never underlined while unconfirmed.
                prediction_style: PredictionStyle::Plain,
                // A phone has no prompt for a pane's links.
                open_urls: cfg!(any(target_os = "linux", target_os = "macos")),
                // A phone answers no pane's clipboard request yet.
                clipboard_requests: cfg!(any(target_os = "linux", target_os = "macos")),
                // ACP questions arrive as AgentSession views.
                subscribe_agent_sessions: true,
                // `[labs] flood-screens`: a flood arrives as screens.
                lag_screens: flood_screens,
                // A native checkpoint encodes Kitty pixels as one history
                // record. A HiDPI browser frame can exceed the 1 MiB default.
                bootstrap_limits: phux_protocol::caps::BootstrapLimits::clamped(
                    phux_protocol::DEFAULT_BOOTSTRAP_CHUNK_BYTES,
                    phux_protocol::MAX_HISTORY_PAGE_BYTES,
                ),
                ..ControlOptions::default()
            },
            ..ClientOptions::default()
        },
    )
    .map_err(|error| format!("could not connect: {error}"))
}

#[cfg(test)]
mod tests;
