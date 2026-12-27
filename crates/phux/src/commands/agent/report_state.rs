//! Hook-only ingress for detector-owned lifecycle state.

#[cfg(test)]
mod tests {
    use phux_protocol::wire::frame::{CommandResult, ErrorCode};

    use super::report_failure;

    #[test]
    fn a_refusal_names_its_code() {
        let reply = CommandResult::error(ErrorCode::TerminalNotFound, "no pane @9");
        assert_eq!(
            report_failure(&reply).as_deref(),
            Some("agent state report refused (pane not found): no pane @9")
        );
        assert_eq!(report_failure(&CommandResult::Ok), None);
    }
}
