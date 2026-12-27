//! The inbox as system notifications: posted, taken back and counted as
//! the list moves, and clicks on them followed.

use phux_client_runtime::control::Event;
use phux_protocol::ids::ResourceId;

use crate::activity::Mark;
use crate::alerts::{Picked, Target};
use crate::inbox::{Item, Waiting};
use crate::palette::pane_label;

use super::super::Desk;

pub(in crate::desk) enum FocusedBefore {
    None,
    AgentState(Option<&'static str>),
    LongCommandFailed,
}

impl Desk {
    /// Post, take back, and count when what they read from moved; then
    /// follow any notification clicked.
    pub(in crate::desk) fn sync_alerts(&mut self) -> bool {
        let rang = self.inbox.alerts.bell.settle(self.clock);
        rang | self.sync_notifications()
    }

    fn sync_notifications(&mut self) -> bool {
        // The main window posts them; a second poster would double each.
        if self.quick.is_some() {
            return false;
        }
        let relisted = self.relist();
        let inputs = self.alert_inputs();
        if self.inbox.synced.as_ref() == Some(&inputs) && !self.inbox.alerts.clicked() {
            return relisted;
        }
        let listed = self.listed_items();
        self.inbox.dismissed.keep_listed(&listed);
        let items = self.inbox_items();
        self.keep_pick(&items);
        if !self.posts_alerts() {
            self.inbox.synced = Some(inputs);
            return relisted;
        }
        let (focused, open) = (inputs.focused, inputs.open);
        let (on_screen, enabled) = (&inputs.on_screen, inputs.enabled);
        let muted = &self.inbox.muted;
        self.inbox.alerts.sync(
            &items,
            |target| match target {
                Target::Inbox => focused && open,
                Target::Terminal { id, .. } => focused && on_screen.contains(id),
            },
            |id| muted.get(id).copied().unwrap_or_default(),
            enabled,
        );
        self.inbox.synced = Some(inputs);
        relisted | self.follow_clicks()
    }

    pub(in crate::desk) fn focused_alert_before(
        &self,
        event: &Event,
        on_screen: &[ResourceId],
    ) -> FocusedBefore {
        if !self.settings.alert_focused {
            return FocusedBefore::None;
        }
        match event {
            Event::AgentMetadata { terminal_id, .. } if on_screen.contains(terminal_id) => {
                FocusedBefore::AgentState(self.activities.agent_state(terminal_id))
            }
            Event::CommandFinished {
                terminal_id,
                exit_code: Some(code),
            } if *code != 0
                && on_screen.contains(terminal_id)
                && self.activities.long_command_running(terminal_id) =>
            {
                FocusedBefore::LongCommandFailed
            }
            _ => FocusedBefore::None,
        }
    }

    pub(in crate::desk) fn alert_focused_edge(&mut self, event: &Event, before: FocusedBefore) {
        match (event, before) {
            (Event::AgentMetadata { terminal_id, .. }, FocusedBefore::AgentState(was))
                if was.is_some_and(|state| state != "done")
                    && self.activities.agent_state(terminal_id) == Some("done") =>
            {
                self.raise_focused_mark(terminal_id, Mark::Done);
            }
            (Event::CommandFinished { terminal_id, .. }, FocusedBefore::LongCommandFailed) => {
                self.raise_focused_mark(terminal_id, Mark::Failed);
            }
            _ => {}
        }
    }

    /// Alert once for a `Done` or `Failed` edge on a pane already in view when
    /// `alert_focused` is enabled, without marking the pane unseen in the
    /// sidebar or inbox.
    fn raise_focused_mark(&mut self, terminal: &ResourceId, mark: Mark) {
        if !self.settings.alert_focused
            || !self.settings.notifications
            || !self.posts_alerts()
            || !self.pane_alerts(terminal)
            || self.activities.mark(terminal) == mark
        {
            return;
        }
        let Some(pane) = self
            .connection
            .topology
            .as_ref()
            .and_then(|topology| topology.pane(terminal))
        else {
            return;
        };
        let item = Item::Terminal(Waiting {
            terminal: pane.terminal_id.clone(),
            session: pane.session_name.clone(),
            label: pane_label(pane),
            agent: self.activities.agent_name(terminal).map(str::to_owned),
            kind: self.activities.agent_kind(terminal).map(str::to_owned),
            mark,
            ask: None,
            host: None,
            background: self.activities.background(terminal),
            recap: pane.recap.clone().filter(|_| mark == Mark::Done),
        });
        if let Some(alert) = crate::alerts::alert(&item) {
            self.inbox.alerts.raise_edge(alert);
        }
    }

    /// Act on the notifications clicked: open what one leads to, or answer
    /// or decide from it where it stands, the window left where it is.
    fn follow_clicks(&mut self) -> bool {
        let clicks = self.inbox.alerts.take_clicks();
        let clicked = !clicks.is_empty();
        for picked in clicks {
            match picked {
                Picked::Open(target) => self.open_alert(target),
                Picked::Answer {
                    terminal,
                    question,
                    text,
                    // A notification shows no Undo, so its answer is not held.
                } => self.send_reply(&terminal, &question, &text),
                Picked::Decide { id, decision } => self.send_decision(&id, decision),
            }
        }
        clicked
    }

    pub(crate) fn open_alert(&mut self, target: Target) {
        crate::alerts::bring_to_front();
        match target {
            Target::Inbox if !self.inbox.open => self.toggle_inbox(),
            Target::Inbox => {}
            Target::Terminal { id, session } => self.show(&id, &session),
        }
    }
}
