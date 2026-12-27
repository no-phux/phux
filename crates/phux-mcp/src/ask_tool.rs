//! `phux_ask`: report that an agent in a pane is asking for human input.

use phux_client::ask::AskRequest;
use serde_json::Value;

use crate::cli_tools::typed_schema;
use crate::tools::ToolSpec;

pub(crate) const SPECS: &[ToolSpec] = &[ToolSpec::verb("phux_ask", schema)];

fn schema() -> Value {
    typed_schema::<AskRequest>(
        "phux_ask",
        "Report that an agent in a pane is asking for human input, emitting the same asked event phux watch observes. Set `wait` to get the person's `answer`.",
    )
}

#[cfg(test)]
mod tests {
    use phux_client::ask::AskedPayload;
    use phux_protocol::ids::ResourceId;
    use serde_json::json;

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
