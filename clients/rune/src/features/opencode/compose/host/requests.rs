use super::{
    Desk, DockHost, El, Pending, TimelineHost, Write, acp_holds, dock, lane, writable_front,
};

fn schedule_zone(mut label: String, zone: Option<&str>) -> String {
    if let Some(zone) = zone.map(str::trim).filter(|s| !s.is_empty()) {
        label.push(' ');
        label.push_str(zone);
    }
    label
}

impl DockHost for Desk {
    fn dock_refocus(&self) -> bool {
        self.phone.is_none()
    }

    fn dock(&self) -> &dock::Dock {
        &self.features.opencode.compose.dock
    }

    fn dock_mut(&mut self) -> &mut dock::Dock {
        &mut self.features.opencode.compose.dock
    }

    fn dock_server(&self) -> Option<&str> {
        Some(&self.features.opencode.compose.dock_context)
    }

    fn dock_pending(&self, id: &str) -> Vec<Pending> {
        let mut pending = Vec::new();
        self.visit_dock_pending(id, &mut |p| {
            pending.push(p.clone());
            std::ops::ControlFlow::Continue(())
        });
        pending
    }

    fn visit_dock_pending(
        &self,
        id: &str,
        visit: &mut dyn FnMut(&Pending) -> std::ops::ControlFlow<()>,
    ) {
        let oc = &self.features.opencode;
        if oc.compose.pending.is_empty() {
            return;
        }
        let Some(front) = writable_front(self) else {
            return;
        };
        let acp = acp_holds(self, front);
        let _ = oc
            .compose
            .pending
            .iter()
            .filter(|p| oc.compose.under(p.session(), id))
            .filter(|p| !(acp && matches!(p, Pending::Permission { .. })))
            .try_for_each(visit);
    }

    fn dock_parent(&self, id: &str) -> Option<String> {
        self.features
            .opencode
            .compose
            .parents
            .get(id)
            .cloned()
            .flatten()
    }

    fn dock_session_label(&self, id: &str) -> Option<String> {
        self.session_title(id)
    }

    /// Keep the one-time decision visible. A menu arrow must never grant access.
    fn dock_permission_menu(&self, id: &str, _trigger: El) -> El {
        let dark = self.theme().map_or_else(
            || self.system_dark.get().unwrap_or(true),
            |theme| theme.dark,
        );
        let p = session_view::palette::pal(dark);
        let once = dock::button(
            &p,
            "perm-once",
            "Allow once",
            dock::Variant::Submit,
            None,
            true,
        );
        super::super::permission_action(self, once, id, "once")
    }

    fn dock_automation_schedule(&self, trigger: &opencode_kit::model::AutomationTrigger) -> String {
        use opencode_kit::model::AutomationTrigger;
        match trigger {
            AutomationTrigger::At { at, tz } => schedule_zone(format!("at {at}"), tz.as_deref()),
            AutomationTrigger::Every { every, tz } => {
                let interval = every.strip_prefix("1 ").unwrap_or(every);
                schedule_zone(format!("every {interval}"), tz.as_deref())
            }
            AutomationTrigger::Cron { cron, tz } => schedule_zone(cron.clone(), tz.as_deref()),
            AutomationTrigger::Event {
                server,
                event,
                args,
            } => {
                let base = format!("{event} on {server}");
                match args.as_ref().filter(|args| !args.is_empty()) {
                    Some(args) => {
                        let detail = args
                            .iter()
                            .map(|(key, value)| format!("{key}={value}"))
                            .collect::<Vec<_>>()
                            .join(", ");
                        format!("{base} ({detail})")
                    }
                    None => base,
                }
            }
        }
    }

    fn dock_reply_permission(&mut self, id: &str, decision: &str) {
        let Some(session) = self.request_session(id) else {
            return;
        };
        let write = Write::Permission {
            session,
            request: id.to_owned(),
            decision: decision.to_owned(),
        };
        self.send_answer(id, write);
    }

    fn dock_submit_form(&mut self, id: &str) {
        let compose = &self.features.opencode.compose;
        let Some(Pending::Form {
            session,
            directory,
            fields,
            ..
        }) = compose.pending.iter().find(|p| p.id() == id).cloned()
        else {
            return;
        };
        let Some(answer) = compose.dock.answer(id, &fields) else {
            return;
        };
        let write = Write::Form {
            session,
            form: id.to_owned(),
            answer,
            directory,
        };
        self.send_answer(id, write);
    }

    fn dock_dismiss_form(&mut self, id: &str) {
        let Some(Pending::Form {
            session, directory, ..
        }) = self
            .features
            .opencode
            .compose
            .pending
            .iter()
            .find(|p| p.id() == id)
            .cloned()
        else {
            return;
        };
        let write = Write::CancelForm {
            session,
            form: id.to_owned(),
            directory,
        };
        self.send_answer(id, write);
    }

    fn dock_waiting(&self, id: &str) -> bool {
        let compose = &self.features.opencode.compose;
        compose.pending.iter().any(|p| p.id() == id)
    }

    fn dock_busy(&self, id: &str) -> bool {
        self.features.opencode.compose.replying.contains_key(id)
    }
}

impl Desk {
    /// The session that raised request `id`.
    pub(in crate::features::opencode::compose) fn request_session(
        &self,
        id: &str,
    ) -> Option<String> {
        let compose = &self.features.opencode.compose;
        let p = compose.pending.iter().find(|p| p.id() == id)?;
        Some(p.session().to_owned())
    }

    /// Send a dock answer, its buttons off until OpenCode settles it. Guards
    /// against duplicate submission and verifies the request is still an
    /// admissible pending decision for the current front pane.
    fn send_answer(&mut self, id: &str, write: Write) {
        if self.features.opencode.compose.replying.contains_key(id) {
            return;
        }
        let Some(active) = self.features.opencode.active.clone() else {
            return;
        };
        if !self.dock_pending(&active).iter().any(|p| p.id() == id) {
            return;
        }
        let Some((_, lane, receipt_lane)) = lane(self) else {
            return;
        };
        if lane.send(write).is_ok() {
            self.features
                .opencode
                .compose
                .replying
                .insert(id.to_owned(), receipt_lane);
        }
    }
}
