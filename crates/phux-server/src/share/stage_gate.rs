//! Test-only barriers in the staged-write path. A quota test arms one for
//! its own actor so two of that actor's writers meet at the racy step.

/// A test gate: the actor whose writers park on the barrier. Other tests
/// share this process under `cargo test`, so their writers pass straight by.
type StageGate = std::sync::Mutex<Option<(String, std::sync::Arc<std::sync::Barrier>)>>;

fn wait_gate(gate: &StageGate, actor: &str) {
    let barrier = gate
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .filter(|(armed, _)| armed == actor)
        .map(|(_, barrier)| barrier.clone());
    if let Some(barrier) = barrier {
        barrier.wait();
    }
}

fn set_gate(gate: &StageGate, armed: Option<(&str, usize)>) {
    *gate
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = armed.map(|(actor, parties)| {
        (
            actor.to_owned(),
            std::sync::Arc::new(std::sync::Barrier::new(parties)),
        )
    });
}

/// First chunks wait here after the temp file exists and before the cap insert.
pub(super) fn wait_stage_cap_gate(actor: &str) {
    wait_gate(&STAGE_CAP_GATE, actor);
}

pub(super) fn arm_stage_cap_gate(actor: &str, parties: usize) {
    set_gate(&STAGE_CAP_GATE, Some((actor, parties)));
}

pub(super) fn clear_stage_cap_gate() {
    set_gate(&STAGE_CAP_GATE, None);
}

static STAGE_CAP_GATE: StageGate = std::sync::Mutex::new(None);

/// Both writers wait here when a quota test has armed the gate.
pub(super) fn wait_stage_quota_gate(actor: &str) {
    wait_gate(&STAGE_QUOTA_GATE, actor);
}

pub(super) fn arm_stage_quota_gate(actor: &str, parties: usize) {
    set_gate(&STAGE_QUOTA_GATE, Some((actor, parties)));
}

pub(super) fn clear_stage_quota_gate() {
    set_gate(&STAGE_QUOTA_GATE, None);
}

static STAGE_QUOTA_GATE: StageGate = std::sync::Mutex::new(None);
