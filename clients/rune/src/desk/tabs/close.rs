//! Close a tab, asking first when it is busy, and submit confirmed terminal
//! closes through the window's connection.

use phux_client_runtime::control::Status;
use phux_protocol::ids::ResourceId;

use super::{LOCKED, Tab};
use crate::desk::{Desk, NoticeKind, Pending};

impl Desk {
    /// Close every terminal of a tab. With the setting on, asks first unless
    /// each one is vouched idle.
    pub fn close_tab(&mut self, index: usize) {
        let Some(tab) = self.connection.tabs.list.get(index).cloned() else {
            return;
        };
        if let Some(asked) = self.close_tab_unless_busy(&tab) {
            // The question is about the tab on screen.
            self.select_tab(index);
            self.pending = Some(Pending::CloseTab(asked));
        }
    }

    /// Close `tab` unless it is locked or busy: the terminals to ask about
    /// when one is busy.
    pub(super) fn close_tab_unless_busy(&mut self, tab: &Tab) -> Option<Vec<ResourceId>> {
        if tab.locked {
            self.say(NoticeKind::Info, LOCKED);
            return None;
        }
        let (documents, terminals): (Vec<_>, Vec<_>) =
            (tab.members().cloned()).partition(|id| self.is_document(id));
        if !documents.is_empty() {
            self.hide_documents(&documents);
        }
        if terminals.iter().any(|id| self.asks_to_close(id)) {
            return Some(terminals);
        }
        if !terminals.is_empty() {
            self.retire_terminals(terminals);
        }
        None
    }

    pub(in crate::desk) fn request_terminal_close(&mut self, ids: Vec<ResourceId>) -> bool {
        if ids.is_empty() {
            return true;
        }
        let request = self.connection.client.as_ref().and_then(|client| {
            client.with_control(|control| {
                if control.connection_epoch() != self.connection.view_epoch
                    || control.status() != Status::Attached
                {
                    return None;
                }
                let (local, satellites): (Vec<_>, Vec<_>) =
                    ids.into_iter().partition(ResourceId::is_local);
                let mut request = if local.is_empty() {
                    None
                } else {
                    Some(control.close_terminals(local)?)
                };
                // The hub has no organization activation for a satellite.
                // Close its pane by the same routed id its stream uses.
                for id in satellites {
                    request = Some(control.kill_terminal(&id));
                }
                request
            })
        });
        self.report_close_submission(request)
    }

    pub(in crate::desk) fn report_close_submission(&mut self, request: Option<u32>) -> bool {
        if request.is_some() {
            return true;
        }
        self.fail(
            "Couldn't close that pane: the connection to phux isn't ready for it. Reconnect, \
             then try again.",
            "Retry",
            Self::reconnect,
        );
        false
    }
}
