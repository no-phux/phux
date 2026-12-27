//! JSON adapter for the connected server's typed public operations.

mod questions;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describe_keeps_the_authority_and_unknown_server_operations() {
        let catalog = json!({
            "schema_version": 1, "authority": "origin", "instance": "epoch",
            "operations": [{"name": "future.operation", "retry": "unknown"}]
        });
        let result = describe(&catalog, "future.operation").unwrap();
        assert_eq!(result["authority"], "origin");
        assert_eq!(result["instance"], "epoch");
        assert_eq!(result["operation"]["retry"], "unknown");
        assert!(describe(&catalog, "missing").is_none());
        let refusal =
            |name| unknown_operation("server does not describe", name, operation_names(&catalog));
        assert!(refusal("future.operaton").contains("did you mean 'future.operation'?"));
        assert_eq!(
            refusal("terminal.creat"),
            "server does not describe 'terminal.creat'"
        );
    }

    #[test]
    fn list_aligns_summaries_and_quiet_keeps_names() {
        let catalog = json!({"operations": [
            {"name": "resource.show"}, {"name": "terminal.create"}, {"name": "future.op"}
        ]});
        assert_eq!(
            list_lines(&catalog, false),
            [
                "resource.show    Inspect a resource by exact durable key.",
                "terminal.create  Commit a new terminal's placement and launch intent.",
                "future.op        (not known to this phux; see `phux api describe`)",
            ]
        );
        assert_eq!(
            list_lines(&catalog, true),
            ["resource.show", "terminal.create", "future.op"]
        );
    }

    #[test]
    fn resource_call_refuses_live_handles_and_stdin_has_a_bound() {
        assert!(parse_request(PublicOperation::ResourceShow, "\"@7\"").is_err());
        assert!(read_limited(&vec![b'a'; MAX_REQUEST_BYTES + 1][..]).is_err());
    }

    #[test]
    fn stdin_limit_counts_utf8_bytes_and_rejects_invalid_encoding() {
        let input = "é".repeat(MAX_REQUEST_BYTES / 2);
        assert_eq!(read_limited(input.as_bytes()).unwrap(), input);
        assert!(read_limited([0xff].as_slice()).is_err());
    }
}
