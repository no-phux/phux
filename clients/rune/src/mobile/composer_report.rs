//! Bounded forensic state, not an input-delivery or qualification verdict.
use phux_client_runtime::control::DeliveryOutcome;
use serde_json::{Value, json};

use super::State;

pub(super) fn delivery(state: &State) -> Value {
    let Some(draft) = state
        .active_composer()
        .and_then(|owner| state.composer_draft(owner))
    else {
        return Value::Null;
    };
    let result = draft.delivery.as_ref().map(|result| {
        let outcome = match result.outcome {
            DeliveryOutcome::Delivered => "delivered",
            DeliveryOutcome::Refused => "refused",
            DeliveryOutcome::Unknown => "unknown",
        };
        json!({
            "delivery_id": result.id,
            "outcome": outcome,
            "same_text": result.same_text,
            "composing": result.composing,
            "code": result.code,
            "ready_before_submit": result.ready_before_submit,
            // The exact reset branch at settlement, not today's draft emptiness.
            "cleared": result.outcome == DeliveryOutcome::Delivered
                && result.same_text && !result.composing,
        })
    });
    json!({
        "pending_id": draft.sending.as_ref().map(|submission| submission.id),
        "last_result": result,
    })
}
