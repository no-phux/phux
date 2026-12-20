use super::*;

#[test]
#[ignore = "spawns a real phux server; starves in the full parallel pool. Run via `just e2e`."]
fn session_close_prints_its_document_under_json_and_its_line_without() {
    let server = start_server();
    let pane = format!("@{}", server.spawn_pane(Path::new("/bin/cat")));

    let session = server.session_open(&pane, "claude", None);
    let closed = server.json_global(&["agent", "session", "close", &pane, "--json"]);
    assert_eq!(
        closed,
        serde_json::json!({ "schema_version": 1, "resource": session, "closed": true })
    );

    let session = server.session_open(&pane, "claude", None);
    let line = server.success_global(&["agent", "session", "close", &pane]);
    assert_eq!(line, format!("{session}\tclosed\n"));

    // Nothing left to close: `--json` refuses with the error document.
    let refusal = server.refusal(&["agent", "session", "close", &pane, "--json"], 2);
    assert_eq!(refusal["error"]["code"], "no_agent_session", "{refusal}");
}
