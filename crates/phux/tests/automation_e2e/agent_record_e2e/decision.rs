#[test]
#[ignore = "spawns an isolated server and work keeper; run via just e2e"]
fn decision_observes_declared_harnesses_without_inventing_a_reply() {
    let server = ServerGuard::builder("decision").isolated_home().start();
    for kind in ["opencode", "claude", "codex", "pi", "shell"] {
        server.agent(&[
            "set", SESSION, "--name", "worker", "--kind", kind, "--state", "blocked",
        ]);
        let listed = server.json(&["decision", "list", "--json"]);
        assert!(listed["live_error"].is_null(), "{listed}");
        let item = &listed["items"][0];
        assert_eq!(item["provenance"]["harness"], kind, "{listed}");
        assert_eq!(item["provenance"]["session"], SESSION);
        assert_eq!(item["actions"], serde_json::json!([]));
        let params = serde_json::json!({"id":item["id"]}).to_string();
        assert_eq!(
            server.json(&["decision", "get", &params, "--json"])["item"],
            *item
        );
        server.agent(&["clear", SESSION]);
        assert_ne!(server.run(&["decision", "get", &params, "--json"]).0, 0);
    }
}

#[test]
#[ignore = "spawns an isolated server and work keeper; run via just e2e"]
fn decision_rule_failure_on_page_two_restarts_the_default_queue() {
    use serde_json::json;

    let server = ServerGuard::builder("rule").isolated_home().start();
    for urgency in [2, 1] {
        let put = json!({"source":format!("job-{urgency}"),"source_revision":1,
            "title":"Review","urgency":urgency,"payload":{"kind":"free_text","prompt":"Next?"},
            "provenance":{"host":"local"}});
        server.success(&["decision", "put", &put.to_string(), "--json"]);
    }
    let list = |params: &serde_json::Value| {
        server.json(&["decision", "list", &params.to_string(), "--json"])
    };
    let mut params = json!({"limit":1,"rule":"if item.urgency == 1 then while true do end end; return {hide=true}"});
    let first = list(&params);
    assert_eq!(first["items"], json!([]));
    assert!(first["next_cursor"].is_string());
    params["cursor"] = first["next_cursor"].clone();
    let fallback = list(&params);
    assert!(fallback["rule_error"].is_string(), "{fallback}");
    assert_eq!(fallback["items"], list(&json!({"limit":1}))["items"]);
    assert_eq!(fallback["items"][0]["urgency"], 2);
}
