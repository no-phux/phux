//! Private invocation authority. This owner is rebuilt on every attach; Jobs
//! deliberately never owns a portable action's dialogue or continuation.
use super::connection::Connection;
use super::pane_state::AttachKernel;
use phux_client_core::input_replay::ReplayDisposition;
use phux_plugin::session::ActionSession;
use phux_plugin::wire::{Capability, EffectReply, EffectResult};
use phux_plugin::{ActionContext, PluginActionRequest};
use phux_protocol::ResourceId;
use phux_protocol::wire::frame::{Command, LiveTarget, TerminateMode};
use std::collections::BTreeMap;

pub(super) mod dialog;

pub(in crate::attach) const CAPABILITIES: &[Capability] = &[
    Capability::ClientPick,
    Capability::ClientInput,
    Capability::PanesRead,
    Capability::PanesFocus,
    Capability::PanesResize,
    Capability::PanesOpen,
    Capability::PanesClose,
    Capability::PanesPaste,
    Capability::ClientNotify,
];

pub(in crate::attach) struct Sessions {
    pub config_path: std::path::PathBuf,
    pub queued: Option<Launch>,
    pub profiles: std::collections::VecDeque<super::plugin_profiles::Open>,
    pub poll_at: Option<tokio::time::Instant>,
    pub active: Option<Invocation>,
}

pub(in crate::attach) struct Launch {
    pub request: PluginActionRequest,
    pub generation: u64,
    pub anchor: Option<ResourceId>,
    pub anchor_group: Option<[u8; 16]>,
    pub replica: Option<phux_client_core::session::ReplicaKey>,
    pub holder: Option<phux_protocol::ids::ClientId>,
}

pub(in crate::attach) struct Invocation {
    pub session: ActionSession,
    pub plugin: String,
    pub completion_seen: bool,
    pub pending_binds: std::collections::HashMap<u32, ResourceId>,
    pub context: ActionContext,
    pub generation: u64,
    pub server: Vec<u8>,
    pub anchor: Option<ResourceId>,
    pub anchor_group: Option<[u8; 16]>,
    pub replica: Option<phux_client_core::session::ReplicaKey>,
    pub holder: Option<phux_protocol::ids::ClientId>,
    pub pending: Option<Pending>,
    pub owned: BTreeMap<String, OwnedPane>,
    pub control: Option<Connection>,
    pub next_handle: u64,
}

pub(in crate::attach) enum Pending {
    Dialog { id: u64, answer: dialog::Answer },
    Paste { id: u64, operation: String },
}

pub(in crate::attach) struct OwnedPane {
    pub target: LiveTarget,
    pub group: Option<[u8; 16]>,
}

impl Default for Sessions {
    fn default() -> Self {
        Self {
            config_path: phux_config::loader::config_path(),
            queued: None,
            active: None,
            profiles: std::collections::VecDeque::new(),
            poll_at: None,
        }
    }
}

impl Sessions {
    pub(in crate::attach) fn busy(&self) -> bool {
        self.queued.is_some() || self.active.is_some() || !self.profiles.is_empty()
    }

    pub(in crate::attach) fn observe_reports(
        &mut self,
        reports: &[phux_client_core::input_replay::ReplayReport],
    ) {
        let Some(invocation) = self.active.as_mut() else {
            return;
        };
        let Some(Pending::Paste { id, operation }) = &invocation.pending else {
            return;
        };
        let Some(report) = reports
            .iter()
            .find(|report| report.operation_id == *operation)
        else {
            return;
        };
        let result = match report.disposition {
            ReplayDisposition::Delivered => success(phux_plugin::wire::EffectValue::Pasted),
            ReplayDisposition::Refused => refused(&report.message),
            ReplayDisposition::Unknown => EffectResult::UnknownDelivery {
                reason: report.message.clone(),
            },
        };
        let id = *id;
        invocation.pending = None;
        invocation.reply(id, result);
    }
}

impl Invocation {
    pub(in crate::attach) fn locally_current(
        &self,
        generation: u64,
        server: Option<&[u8]>,
        kernel: &AttachKernel,
    ) -> bool {
        if self.generation != generation || server != Some(self.server.as_slice()) {
            return false;
        }
        match (&self.anchor, &self.replica) {
            // A terminal resize replaces its replica cut, not its execution.
            // Fresh organization admission checks the exact activation before
            // effects and dialog replies; closure still retires immediately.
            (Some(anchor), Some(_)) => kernel.published(anchor).is_some(),
            (None, None) => true,
            _ => false,
        }
    }

    pub(in crate::attach) fn reply(&self, id: u64, result: EffectResult) {
        if self.session.try_reply(EffectReply { id, result }).is_err() {
            self.session.cancel();
        }
    }

    pub(in crate::attach) fn retire_dialog(&mut self) {
        if let Some(Pending::Dialog { answer, .. }) = self.pending.take() {
            answer.retire();
        }
    }

    pub(in crate::attach) async fn shutdown(&mut self) {
        self.session.cancel();
        self.retire_dialog();
        let owned = std::mem::take(&mut self.owned);
        if let Some(conn) = self.control.take() {
            retire_panes(conn, self.server.clone(), owned).await;
        }
        if !self.completion_seen
            && tokio::time::timeout(std::time::Duration::from_secs(2), self.session.finish())
                .await
                .is_err()
        {
            tracing::warn!(plugin = %self.plugin, "plugin child cleanup deadline exceeded");
        }
    }
}

impl Drop for Invocation {
    fn drop(&mut self) {
        self.session.cancel();
        self.retire_dialog();
        // Only disposable executions this invocation created, with their exact
        // instance+activation. Never kill an arbitrary resource on view close.
        let owned = std::mem::take(&mut self.owned);
        if owned.is_empty() {
            return;
        }
        let Some(conn) = self.control.take() else {
            return;
        };
        tokio::spawn(retire_panes(conn, self.server.clone(), owned));
    }
}

async fn retire_panes(mut conn: Connection, server: Vec<u8>, owned: BTreeMap<String, OwnedPane>) {
    if conn.server_id() != Some(server.as_slice()) {
        return;
    }
    let retired = tokio::time::timeout(std::time::Duration::from_secs(3), async {
        for pane in owned.into_values() {
            let command = Command::ResourceTerminate {
                operation: phux_client::org::mint_operation(), target: pane.target, mode: TerminateMode::Force,
            };
            if let Err(error) = phux_client::org::request(&mut conn, 1, command).await {
                tracing::warn!(%error, "plugin pane retirement unconfirmed; never retry by resource handle");
            }
        }
    }).await;
    if retired.is_err() {
        tracing::warn!("plugin pane retirement deadline; reconcile owned executions");
    }
}

pub(in crate::attach) fn capture_group(
    workspace: &crate::layout::ArrangementDoc,
    focused: Option<&ResourceId>,
) -> Option<[u8; 16]> {
    let focused = focused?;
    let group = workspace.groups.get(workspace.active)?;
    let tree = group.state.tree.as_ref()?;
    crate::layout::leaves(tree)
        .contains(focused)
        .then_some(group.id)
}

pub(in crate::attach) const fn success(value: phux_plugin::wire::EffectValue) -> EffectResult {
    EffectResult::Success { value }
}
pub(in crate::attach) fn refused(reason: impl Into<String>) -> EffectResult {
    EffectResult::Refused {
        reason: reason.into(),
    }
}
