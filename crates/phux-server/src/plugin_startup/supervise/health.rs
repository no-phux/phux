//! Project the actual owner slots, never manifest validity, into local evidence.
use phux_plugin::activation::{ActivationStatus as Status, EntryObservation, MAX_ENTRIES};
use tokio::time::Instant;

use super::{Phase, Slot, StartupSpec, Supervisor};

impl Supervisor {
    pub(super) fn publish_observation(&mut self) {
        let Some(observation) = &self.observation else {
            return;
        };
        let stopped = self.paused || self.root.is_cancelled();
        let mut entries: Vec<_> = self.slots.iter().map(slot_observation).collect();
        if self.paused && entries.is_empty() {
            entries.extend(
                self.catalog
                    .admitted
                    .iter()
                    .map(|spec| self::stopped(spec, "server paused")),
            );
        }
        entries.extend(self.catalog.skipped_cap.iter().map(|spec| {
            let mut entry = self::stopped(spec, "global sidecar cap");
            entry.status = Status::CapSkipped;
            entry
        }));
        self.observe_hooks(&mut entries, stopped);
        append_retired(&mut entries, &self.retired);
        observation.lock().update(entries, stopped);
        self.report_at = Instant::now() + super::super::observation::HEARTBEAT;
    }

    fn observe_hooks(&self, entries: &mut Vec<EntryObservation>, stopped: bool) {
        let Some(hooks) = &self.catalog.hooks else {
            return;
        };
        for hook in &hooks.plugin_events {
            let (status, reason) = if stopped {
                (Status::Stopped, "hook owner paused or stopped")
            } else if self
                .hooks
                .as_ref()
                .is_some_and(crate::hooks::HookDispatcher::is_live)
            {
                (
                    Status::Active,
                    "installed in live hook dispatcher; execution is event-driven",
                )
            } else {
                (
                    Status::RestartRequired,
                    "server has no live hook dispatcher; restart required",
                )
            };
            entries.push(EntryObservation {
                plugin_id: hook.plugin_id.clone(),
                entry_id: hook.event_id.clone(),
                kind: "event".into(),
                plugin_root: hook.plugin_root.clone(),
                status,
                pid: None,
                retry_after_ms: None,
                reason: reason.into(),
            });
        }
    }
}

fn append_retired(entries: &mut Vec<EntryObservation>, retired: &[EntryObservation]) {
    let mut bytes: usize = 0;
    for entry in retired {
        if entries.len() >= MAX_ENTRIES {
            break;
        }
        if entries.iter().any(|current| same_key(current, entry)) {
            continue;
        }
        let Ok(encoded) = serde_json::to_vec(entry) else {
            continue;
        };
        bytes = bytes.saturating_add(encoded.len());
        if bytes > 32_768 {
            break;
        }
        entries.push(entry.clone());
    }
}

/// A current owner (including `CapSkipped`) supersedes a retirement tombstone.
fn same_key(current: &EntryObservation, retired: &EntryObservation) -> bool {
    current.plugin_id == retired.plugin_id
        && current.entry_id == retired.entry_id
        && current.kind == retired.kind
}

fn slot_observation(slot: &Slot) -> EntryObservation {
    let mut entry = stopped(&slot.spec, &slot.reason);
    entry.status = match slot.phase {
        Phase::Live => Status::Running,
        Phase::Backoff { until } => {
            entry.retry_after_ms = Some(
                u64::try_from(until.saturating_duration_since(Instant::now()).as_millis())
                    .unwrap_or(u64::MAX),
            );
            Status::Backoff
        }
        Phase::GaveUp => Status::GaveUp,
        Phase::CleanExit => Status::Stopped,
    };
    entry.pid = slot
        .child
        .as_ref()
        .and_then(super::super::spawn::GroupChild::pid);
    entry
}

pub(super) fn stopped(spec: &StartupSpec, reason: &str) -> EntryObservation {
    EntryObservation {
        plugin_id: spec.plugin_id.clone(),
        entry_id: spec.startup_id.clone(),
        kind: "startup".into(),
        plugin_root: spec.plugin_root.clone(),
        status: Status::Stopped,
        pid: None,
        retry_after_ms: None,
        reason: super::super::observation::bounded_reason(reason),
    }
}
