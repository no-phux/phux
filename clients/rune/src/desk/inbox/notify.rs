//! The inbox as system notifications: posted, taken back and counted as
//! the list moves, and clicks on them followed.

use crate::alerts::{Picked, Target};

use super::super::Desk;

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
                } => self.answer(&terminal, &question, &text),
                Picked::Decide { id, decision } => self.decide(&id, decision),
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
