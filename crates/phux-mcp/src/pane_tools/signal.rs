//! `phux_signal`: one `SIGNAL_TERMINAL` through the path `phux signal` takes.

use phux_client::agent::document::V1;
use phux_client::pane_requests::SignalRequest;
use phux_client::signal::{LeaseOutcome, signal_named};
use serde_json::{Value, json};

use super::document::SignalDocument;
use super::idempotency_key;
use crate::cli_tools::typed_args;
use crate::tools::{ToolError, incomplete_view_miss, parse_selector, socket_arg};

/// `phux_signal` — one `SIGNAL_TERMINAL` to the resolved pane's process
/// group (ADR-0033), through [`phux_client::signal::deliver`].
pub(crate) async fn signal(args: &Value) -> Result<Value, ToolError> {
    // `confirm` was checked by the shared table (ADR-0128) before dispatch.
    let SignalRequest {
        target,
        signal,
        idempotency_key: key,
        ..
    } = typed_args(args)?;
    let Some(wire) = signal_named(&signal) else {
        return Err(ToolError::new(format!(
            "unknown signal {}",
            phux_protocol::text::quoted(&signal)
        )));
    };
    let key = key.as_deref().map(idempotency_key).transpose()?;
    let socket = socket_arg(args)?;
    let selector = parse_selector(&target)?;
    let mut notices = Vec::new();
    let delivered =
        match phux_client::signal::deliver(&socket, &selector, wire, key, &mut notices).await {
            Ok(delivered) => delivered,
            Err(err) => return Err(signal_error(&target, err)),
        };
    crate::tools::warn_partial_view("signal", &notices);
    match delivered.outcome {
        LeaseOutcome::Ok => Ok(json!(SignalDocument {
            schema_version: V1,
            signaled: true,
            target,
            signal,
        })),
        LeaseOutcome::Refused(message) => Err(ToolError::new(format!(
            "signal refused for {target}: {message}"
        ))),
        LeaseOutcome::Unexpected(other) => Err(ToolError::new(format!(
            "{target}: {}",
            phux_client::explain::explain_unexpected("signal", &other)
        ))),
    }
}

fn signal_error(target: &str, err: phux_client::signal::SignalError) -> ToolError {
    use phux_client::signal::SignalError;
    match err {
        SignalError::Miss { degradation } if degradation.is_complete() => {
            ToolError::new("no such target")
        }
        SignalError::Miss { degradation } => incomplete_view_miss(target, degradation.notices()),
        SignalError::Agent(err) => crate::tools::agent_resolve_error(&err),
        SignalError::Ambiguous(message) => ToolError::new(message),
        SignalError::WrongKind(err) => crate::tools::wrong_kind_error("phux_signal", &err),
        SignalError::Attach(err) => err.into(),
    }
}
