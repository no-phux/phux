//! Spawn receipts keep their original source; extension/popup owners get the
//! first refusal before ordinary placement and automatic selection.
use super::{Client, Desk, NoticeKind, ResourceId};

impl Desk {
    pub(super) fn creation(
        &mut self,
        client: &Client,
        request: u32,
        outcome: phux_client_runtime::control::TerminalCreationOutcome,
    ) -> bool {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if self.plugin_creation(client, request, &outcome) {
            return true;
        }
        self.apply_connection(
            client,
            phux_client_runtime::control::Event::TerminalCreation {
                request_id: request,
                outcome,
            },
        )
    }

    pub(super) fn spawned(
        &mut self,
        client: &Client,
        request: u32,
        id: Option<ResourceId>,
        error: Option<String>,
    ) -> bool {
        if self.popup_spawned(client, request, id.as_ref(), error.as_deref()) {
            return true;
        }
        let Some(follow) = self.qualify_spawn_receipt(client, request, id.as_ref()) else {
            return true;
        };
        let source = self.connection.resources.starting.remove(&request);
        if let Some((new, source)) = id.as_ref().zip(source) {
            self.connection
                .resources
                .producers
                .insert(new.clone(), source);
        }
        if let Some(new) = &id
            && let Some((session, placement)) = self.connection.pending_splits.remove(&request)
        {
            self.place_split(client, new, placement, session, follow);
            return true;
        }
        let ours = self.connection.pending_spawns.contains(&request)
            || self.connection.pending_splits.contains_key(&request);
        if !ours {
            return false;
        }
        self.connection.pending_spawns.retain(|id| *id != request);
        self.connection.pending_splits.remove(&request);
        self.finish_spawn_selection(id, error, source, follow);
        true
    }

    fn finish_spawn_selection(
        &mut self,
        id: Option<ResourceId>,
        error: Option<String>,
        source: Option<super::super::resources::Source>,
        follow: bool,
    ) {
        match id {
            Some(id) if follow => self.want_automatic(id),
            Some(_) => {}
            None => {
                let error = error.unwrap_or_else(|| "spawn failed".to_owned());
                let text = source.map_or_else(
                    || error.clone(),
                    |source| format!("Mirror not started: {error}. {}", source.prerequisites()),
                );
                self.say(NoticeKind::Error, text);
            }
        }
    }

    fn qualify_spawn_receipt(
        &mut self,
        client: &Client,
        request: u32,
        id: Option<&ResourceId>,
    ) -> Option<bool> {
        let origin = self.connection.spawn_servers.remove(&request);
        let follow = origin
            .as_ref()
            .is_some_and(|origin| origin.choice == self.connection.view_choice);
        let ours = self.connection.pending_spawns.contains(&request)
            || self.connection.pending_splits.contains_key(&request);
        if ours
            && id.is_some()
            && origin
                .as_ref()
                .is_none_or(|origin| !origin.owns_client(client))
        {
            self.forget_spawn_continuation(request);
            return None;
        }
        if let Some(id) = id
            && let Some(origin) = origin
        {
            let intent =
                super::super::view_intent::ViewIntent::new(client, id, origin.server, origin.epoch);
            if intent.refused() {
                self.forget_spawn_continuation(request);
                self.say(NoticeKind::Error, "Pending pane view cancelled: its original source is no longer available. Check the server’s panes in the palette before retrying; a producer may already be running.");
                return None;
            }
            if follow {
                self.connection.view_intents.insert(id.clone(), intent);
            } else {
                self.connection
                    .view_intents
                    .entry(id.clone())
                    .or_insert(intent);
            }
        }
        Some(follow)
    }

    fn forget_spawn_continuation(&mut self, request: u32) {
        self.connection
            .pending_spawns
            .retain(|pending| *pending != request);
        self.connection.pending_splits.remove(&request);
        self.connection.resources.starting.remove(&request);
    }
}
