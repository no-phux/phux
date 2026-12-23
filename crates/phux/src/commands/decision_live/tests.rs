use super::*;

const RULE: &str = include_str!("../../../../../examples/lua/attention.lua");

fn pending() -> Result<Live, serde_json::Error> {
    serde_json::from_value(json!({
        "id":"0123456789abcdef0123456789abcdef",
        "requester":{"client":3,"credential_id":"workload"},
        "method":"SIGNAL_TERMINAL","signal":"kill","subjects":["terminal:4"],
        "requested_at_ms":1,"expires_at_ms":10000
    }))
    .map(hold)
}

fn approve(item: &Decision) -> Act {
    Act {
        id: item.id.clone(),
        expected_revision: item.revision,
        request_id: "test".into(),
        action: Action::Approve,
        value: None,
    }
}

#[test]
fn rules_cannot_expand_a_live_grant() -> Result<(), String> {
    let mut live = pending().map_err(message)?;
    let mut act = approve(&live.item);
    live.validate(&act, Some(RULE))?;
    assert!(live.validate(&act, Some("return {}")).is_err());
    act.expected_revision += 1;
    assert!(live.validate(&act, Some(RULE)).is_err());
    act.expected_revision -= 1;
    if let Route::Hold(record) = &mut live.route {
        record.requester.credential_id = None;
    }
    assert!(live.validate(&act, Some("return {approve=true}")).is_err());
    live.route = Route::Observe;
    assert!(live.validate(&act, Some(RULE)).is_err());
    Ok(())
}

#[test]
fn list_rule_only_changes_the_copy() -> Result<(), String> {
    let live = pending().map_err(message)?;
    let mut closed = row(
        "done".into(),
        "done".into(),
        Payload::FreeText {
            prompt: String::new(),
        },
        255,
        0,
    );
    closed.state = State::Resolved;
    let mut items = vec![closed, live.item.clone()];
    rank(&mut items, Some(RULE))?;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].urgency, 250);
    assert_eq!(live.item.urgency, 220);
    assert_eq!(items[0].state, State::NeedsYou);
    Ok(())
}

#[test]
fn a_late_budget_error_leaves_the_default_rows_intact() -> Result<(), String> {
    let mut rows = vec![pending().map_err(message)?.item; 2];
    rows[1].urgency = 0;
    let original = rows.clone();
    let rule = "if item.urgency == 0 then while true do end end; return {hide=true}";
    assert!(rank(&mut rows, Some(rule)).is_err());
    assert_eq!(rows, original);
    Ok(())
}

#[test]
fn live_overflow_preserves_keeper_cursor_and_detects_replacement() -> Result<(), String> {
    let params = json!({"limit":1});
    let mut rows = vec![pending().map_err(message)?.item; 2];
    rows[1].id = "keeper".into();
    let mut original = json!({"next_cursor":"keeper:1"});
    let mut first = original.clone();
    page(&params, &mut first, &rows, None)?;
    assert_eq!(first["items"].as_array().map(Vec::len), Some(1));
    let cursor = first["next_cursor"]
        .as_str()
        .and_then(|s| s.strip_prefix("live:"));
    let mut second = original.clone();
    page(&params, &mut second, &rows, cursor)?;
    assert_eq!(second["items"][0]["id"], "keeper");
    assert_eq!(second["next_cursor"], "keeper:1");
    rows[0].id = "replacement".into();
    assert!(page(&params, &mut original, &rows, cursor).is_err());
    Ok(())
}
