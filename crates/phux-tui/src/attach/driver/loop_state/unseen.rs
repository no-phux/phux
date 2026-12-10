//! Unseen marks (`phux.unseen/v1`): watch every local pane's, and tell the
//! server which panes this client shows (`phux.in-view/v1`), so a look here
//! clears a mark everywhere.

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{FrameKind, RESOURCE_IN_VIEW_KEY, RESOURCE_UNSEEN_KEY, Scope};

use super::{AttachError, Connection};

impl super::SessionLoop {
    /// GET and SUBSCRIBE `phux.unseen/v1` for every local pane, here or in a
    /// peer session, not yet watched; forget panes that are gone. A
    /// satellite's marks are its own server's.
    pub(super) async fn watch_unseen(&mut self, conn: &mut Connection) -> Result<(), AttachError> {
        let live: Vec<ResourceId> = (self.mirror.panes.keys())
            .chain(&self.peers.foreign_agent_subscribed)
            .filter(|id| id.is_local())
            .cloned()
            .collect();
        self.unseen.retain(&live);
        for id in live {
            if !self.unseen.watched.insert(id.clone()) {
                continue;
            }
            let request_id = self.take_request_id();
            self.unseen.reads.insert(request_id, id.clone());
            let scope = Scope::Resource(id);
            let key = RESOURCE_UNSEEN_KEY.to_owned();
            conn.send(&FrameKind::GetMetadata {
                request_id,
                scope: scope.clone(),
                key: key.clone(),
            })
            .await?;
            conn.send(&FrameKind::SubscribeMetadata { scope, key })
                .await?;
        }
        Ok(())
    }

    /// Fold an unseen-mark read or change. `None` when the frame was one.
    pub(super) fn take_unseen(&mut self, frame: FrameKind) -> Option<FrameKind> {
        match frame {
            FrameKind::MetadataValue { request_id, value }
                if self.unseen.reads.contains_key(&request_id) =>
            {
                if let Some(id) = self.unseen.reads.remove(&request_id) {
                    self.fold_unseen(id, value.as_deref());
                }
                None
            }
            FrameKind::Error {
                request_id: Some(request_id),
                ..
            } if self.unseen.reads.remove(&request_id).is_some() => None,
            FrameKind::MetadataChanged {
                scope: Scope::Resource(id),
                key,
                value,
                ..
            } if key == RESOURCE_UNSEEN_KEY => {
                self.fold_unseen(id, value.as_deref());
                None
            }
            other => Some(other),
        }
    }

    /// The sidebar draws the mark, so a change repaints the chrome.
    fn fold_unseen(&mut self, pane: ResourceId, value: Option<&[u8]>) {
        if self.unseen.set(pane, value) {
            self.peer_presentation.chrome_dirty = true;
        }
    }

    /// Report the panes that came into or left view since the last report:
    /// the shown tab's local panes and the floating pane, while the outer
    /// window has focus. `leaving` takes every pane out of view.
    pub(super) async fn report_in_view(&mut self, conn: &mut Connection, leaving: bool) {
        let mut shown: Vec<ResourceId> = Vec::new();
        if !leaving && self.focus_reports.outer() {
            let tiled = (self.mirror.workspace)
                .render_group(self.mirror.zoomed.as_ref())
                .and_then(|group| group.tree.as_ref().map(crate::layout::leaves));
            shown.extend(tiled.unwrap_or_default());
            shown.extend(crate::attach::floating::floating_pane(&self.mirror.panes).cloned());
            shown.retain(|id| id.is_local() && self.mirror.panes.contains_key(id));
        }
        let told = &self.unseen.in_view;
        let came = shown.iter().filter(|id| !told.contains(*id));
        let left = told.iter().filter(|id| !shown.contains(id));
        let reports: Vec<(ResourceId, &[u8])> = (came.map(|id| (id.clone(), &b"true"[..])))
            .chain(left.map(|id| (id.clone(), &b"false"[..])))
            .collect();
        for (pane, value) in reports {
            let frame = FrameKind::SetMetadata {
                request_id: 0,
                scope: Scope::Resource(pane),
                key: RESOURCE_IN_VIEW_KEY.to_owned(),
                value: value.to_vec(),
            };
            if let Err(err) = conn.send(&frame).await {
                tracing::debug!(?err, "in-view report not sent");
            }
        }
        self.unseen.in_view = shown.into_iter().collect();
    }
}
