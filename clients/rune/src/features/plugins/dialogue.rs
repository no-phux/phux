//! Invocation-owned channels and native prompt state. No worker borrows Desk.
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Weak};

use phux_client_runtime::Client;
use phux_plugin::ActionTarget;
use phux_plugin::session::ActionSession;
use phux_plugin::wire::{EffectReply, EffectResult, EffectValue, PickItem};
use phux_protocol::ids::ResourceId;

#[derive(Clone)]
pub(crate) struct Scope {
    /// Retain the original runtime/event owner through native retirement and
    /// window shutdown; never borrow a successor connection for cleanup.
    pub(crate) owner: Arc<Client>,
    pub(crate) client: Weak<Client>,
    pub(crate) namespace: u64,
    pub(crate) epoch: u64,
    pub(crate) generation: u64,
    pub(crate) route: Option<String>,
    pub(crate) target: ActionTarget,
    pub(crate) resource: ResourceId,
    pub(crate) group: [u8; 16],
    pub(crate) plugin: String,
    /// Optional server attach ID. Native view-only attachments have none;
    /// exact private identity remains the original runtime owner + namespace.
    pub(crate) invoking: Option<u32>,
    pub(crate) context: phux_plugin::ActionContext,
    pub(crate) cwd: Option<String>,
    pub(crate) screen_source: Option<(u64, u64)>,
    pub(crate) session: phux_protocol::ids::SessionKey,
    pub(crate) arrangement: phux_protocol::ids::ArrangementKey,
}

impl Scope {
    pub(crate) fn owns(&self, client: &Arc<Client>) -> bool {
        Weak::ptr_eq(&self.client, &Arc::downgrade(client))
    }
}

pub(crate) struct Prompt {
    pub(crate) serial: u64,
    pub(crate) request: u64,
    pub(crate) title: String,
    /// None is text input, Some is a picker (including an empty picker).
    pub(crate) items: Option<Vec<PickItem>>,
    pub(crate) edit: rune::TextEdit,
    pub(crate) selected: usize,
}

impl Prompt {
    pub(crate) fn hits(&self) -> Vec<&PickItem> {
        let query = self.edit.text.to_lowercase();
        self.items
            .as_ref()
            .into_iter()
            .flatten()
            .filter(|item| {
                format!("{} {}", item.label, item.detail)
                    .to_lowercase()
                    .contains(&query)
            })
            .collect()
    }

    pub(crate) fn value(&self) -> Option<EffectValue> {
        if self.items.is_none() {
            return Some(EffectValue::Input {
                text: self.edit.text.clone(),
            });
        }
        self.hits()
            .get(self.selected)
            .map(|item| EffectValue::Pick {
                id: item.id.clone(),
            })
    }
}

pub(crate) struct OwnedPane {
    pub(crate) handle: String,
    pub(crate) resource: ResourceId,
    pub(crate) overlay: bool,
    pub(crate) group: Option<[u8; 16]>,
    pub(crate) identity: Option<ActionTarget>,
    pub(crate) uncertain: bool,
    pub(crate) view: Option<phux_client_runtime::ViewId>,
    pub(crate) zoomed: bool,
}

pub(crate) enum Waiting {
    PreparingOpen {
        request: u64,
        placement: phux_plugin::wire::PluginPanePlacement,
    },
    Paths {
        request: u64,
        query: u32,
    },
    Visible {
        request: u64,
        handle: String,
    },
    Overlay {
        request: u64,
    },
    Layout {
        request: u64,
        operation: phux_protocol::ids::OperationId,
        value: EffectValue,
    },
    Paste {
        request: u64,
        delivery: u64,
    },
    Open {
        request: u64,
        spawn: u32,
        placement: phux_plugin::wire::PluginPanePlacement,
    },
}

pub(crate) struct NativePlan {
    pub(crate) panes: std::collections::VecDeque<(String, phux_plugin::wire::PluginPanePlacement)>,
    pub(crate) result: Option<EffectResult>,
}

/// Immutable host birth receipt, kept independently of an owned view/entry.
#[derive(Clone)]
pub(crate) struct Birth {
    pub(crate) resource: phux_protocol::ids::ResourceKey,
    pub(crate) target: phux_protocol::wire::frame::LiveTarget,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExecutionOwnership {
    Persistent,
    Invocation,
    Withdrawn,
    Relinquished,
}

pub(crate) struct Creation {
    pub(crate) request: u32,
    pub(crate) operation: phux_protocol::ids::OperationId,
    pub(crate) birth: Option<Birth>,
    pub(crate) ownership: ExecutionOwnership,
    pub(crate) observed: bool,
    pub(crate) placement: Option<ActionTarget>,
    pub(crate) termination: Option<(u32, phux_protocol::ids::OperationId)>,
    pub(crate) uncertain: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct UnresolvedCreation {
    pub(crate) request: u32,
    pub(crate) outcome: phux_client_runtime::control::TerminalCreationOutcome,
}

pub(crate) enum ResolveStatus {
    Done,
    Busy,
    Unresolved(String),
}

pub(crate) struct Courier {
    /// Consumed by exactly one native dispatch, only after durable preservation.
    pub(crate) prepared: Option<phux_protocol::ids::OperationId>,
    pub(crate) lease: Option<phux_plugin::InvocationLease>,
    pub(crate) store: phux_plugin::InvocationStore,
    pub(crate) receipt: phux_plugin::InvocationReceipt,
    pub(crate) resolving: Option<Receiver<Result<ResolveStatus, String>>>,
}

pub(crate) struct Preparing {
    pub(crate) operation: phux_protocol::ids::OperationId,
    pub(crate) launch: phux_client_runtime::control::SpawnRequest,
    pub(crate) working: Option<Receiver<Result<Courier, String>>>,
}

pub(crate) struct Dialogue {
    pub(crate) serial: u64,
    pub(crate) scope: Scope,
    pub(crate) starting: Option<Receiver<Result<ActionSession, String>>>,
    pub(crate) session: Option<ActionSession>,
    pub(crate) prompt: Option<Prompt>,
    pub(crate) waiting: Option<Waiting>,
    pub(crate) unresolved: Vec<UnresolvedCreation>,
    pub(crate) creations: Vec<Creation>,
    pub(crate) courier: Option<Courier>,
    pub(crate) courier_start: Option<Preparing>,
    pub(crate) owned: Vec<OwnedPane>,
    pub(crate) next_handle: u64,
    pub(crate) native: Option<NativePlan>,
    pub(crate) closing: Option<String>,
    pub(crate) preparing: Option<Receiver<Result<(), String>>>,
    pub(crate) started: std::time::Instant,
    pub(crate) failures: std::collections::VecDeque<String>,
    pub(crate) completed: bool,
}

impl Dialogue {
    pub(crate) fn handle(&mut self) -> String {
        self.next_handle += 1;
        format!("{}:{}", self.serial, self.next_handle)
    }
    /// A reply queue that cannot accept its sole pending reply is a broken
    /// dialogue, not permission to drop a result or retry an effect.
    pub(crate) fn reply(&mut self, id: u64, result: EffectResult) -> bool {
        if !matches!(result, EffectResult::Success { .. }) {
            while self.failures.len() >= 16 {
                self.failures.pop_front();
            }
            self.failures.push_back(
                format!("Effect {id}: {result:?}")
                    .chars()
                    .take(4096)
                    .collect(),
            );
        }
        if let Some(native) = self.native.as_mut() {
            native.result = Some(result);
            return true;
        }
        self.session
            .as_ref()
            .is_some_and(|session| session.try_reply(EffectReply { id, result }).is_ok())
    }
}
