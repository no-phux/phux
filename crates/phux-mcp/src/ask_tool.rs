//! `phux_ask`: report that an agent in a pane is asking for human input.

use phux_client::ask::{AskRequest, AskedPayload};
use phux_client::read::Verb;
use serde_json::{Value, json};

use crate::cli_tools::{typed_args, typed_schema};
use crate::tools::{ToolError, ToolSpec, parse_selector, resolve_kinded, socket_field};

pub(crate) const SPECS: &[ToolSpec] = &[ToolSpec::in_process("phux_ask", schema, |args| {
    Box::pin(call(args))
})];

async fn call(args: &Value) -> Result<Value, ToolError> {
    let request: AskRequest = typed_args(args)?;
    if request.wait == Some(true) || request.timeout_secs.is_some() {
        return Err(ToolError::new(
            "`wait` needs a phux 2.0 server: this one types the answer into the pane",
        ));
    }
    let socket = socket_field(request.socket.as_deref())?;
    let selector = parse_selector(&request.target)?;
    let target = resolve_kinded(&socket, &selector, false).await?;
    target.require_terminal("phux_ask", Verb::Ask)?;
    let resource = (request.surface.as_deref())
        .map(phux_client::ask::parse_surface)
        .transpose()
        .map_err(ToolError::new)?;
    let payload = AskedPayload {
        id: request.id,
        question: request.question,
        suggestions: request.suggestions,
        elapsed_seconds: request.elapsed_seconds,
        resource,
    };

    if let Err(err) = phux_client::ask::report(&socket, target.id.clone(), payload.clone()).await {
        return Err(target.refused("phux_ask", Verb::Ask, &socket, err).await);
    }
    Ok(json!(payload.document(&target.id)))
}

fn schema() -> Value {
    typed_schema::<AskRequest>(
        "phux_ask",
        "Report that an agent in a pane is asking for human input, emitting the same asked event phux watch observes. On a 2.0 server set `wait` to get the person's `answer`.",
    )
}

#[cfg(test)]
mod tests {
    use phux_protocol::ids::ResourceId;

    use super::*;

    #[test]
    fn satellite_success_output_uses_canonical_selector() {
        let payload = AskedPayload {
            id: "q1".to_owned(),
            question: "Continue?".to_owned(),
            suggestions: vec!["yes".to_owned()],
            elapsed_seconds: Some(5),
            resource: Some(ResourceId::local(9)),
        };
        let value = json!(payload.document(&ResourceId::satellite("region/@build", 7)));
        assert_eq!(value["terminal"], json!("region/@build/@7"));
        assert_eq!(value["event"], json!("asked"));
        assert_eq!(value["id"], json!("q1"));
        assert_eq!(value["schema_version"], json!(1));
        assert_eq!(value["surface"], json!("@9"));
        crate::contract_tests::validate_output("phux_ask", &value);
    }
}
