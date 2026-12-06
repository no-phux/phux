use phux_plugin::wire::{
    ChildMessage, Effect, EffectReply, EffectResult, EffectValue, PickItem, PluginPanePlacement,
    ResizeDirection,
};

#[test]
fn every_typed_effect_round_trips_and_rejects_ambient_authority_fields() {
    let effects = [
        Effect::Pick {
            title: "Pick".into(),
            items: vec![PickItem {
                id: "stable".into(),
                label: "File".into(),
                detail: String::new(),
            }],
        },
        Effect::Input {
            title: "Input".into(),
            initial: String::new(),
        },
        Effect::ReadPanes,
        Effect::ReadScreen,
        Effect::ListPaths {
            query: "src".into(),
        },
        Effect::FocusPane { pane: "@7".into() },
        Effect::ResizePane {
            direction: ResizeDirection::Left,
            amount: 2,
        },
        Effect::OpenPane {
            pane: "sidecar".into(),
            placement: PluginPanePlacement::Overlay,
        },
        Effect::ClosePane {
            handle: "owned-opaque".into(),
        },
        Effect::Paste {
            text: "untrusted".into(),
        },
        Effect::Notify {
            message: "notice".into(),
            error: false,
        },
    ];
    for effect in effects {
        let message = ChildMessage::Request { id: 1, effect };
        let wire = serde_json::to_vec(&message).expect("encode");
        assert_eq!(
            serde_json::from_slice::<ChildMessage>(&wire).expect("decode"),
            message
        );
        let mut injection = serde_json::to_value(&message).expect("value");
        injection["effect"]["socket"] = serde_json::json!("/owner/socket");
        assert!(serde_json::from_value::<ChildMessage>(injection).is_err());
    }
}

#[test]
fn normative_request_reply_spellings_are_stable() {
    let reply = EffectReply {
        id: 1,
        result: EffectResult::Success {
            value: EffectValue::Pick { id: "a".into() },
        },
    };
    let wire = serde_json::to_value(phux_plugin::wire::HostMessage::Reply(reply)).expect("wire");
    assert_eq!(
        wire,
        serde_json::json!({"type":"reply","id":1,"result":{"status":"success","value":{"kind":"pick","id":"a"}}})
    );
    let message: ChildMessage = serde_json::from_value(
        serde_json::json!({"type":"request","id":2,"effect":{"effect":"paste","text":"src/a.rs"}}),
    )
    .expect("normative request");
    assert_eq!(
        message,
        ChildMessage::Request {
            id: 2,
            effect: Effect::Paste {
                text: "src/a.rs".into()
            }
        }
    );
}

#[test]
fn effect_failures_are_logged_independently_using_released_record_enums() {
    let reply = EffectReply {
        id: 9,
        result: EffectResult::UnknownDelivery {
            reason: "no acknowledgement, no retry".into(),
        },
    };
    let record = phux_plugin::run_log::RunRecord::from_effect("test.plugin", "paste", &reply)
        .expect("failure record");
    assert!(!record.succeeded());
    assert!(
        record
            .error
            .as_ref()
            .expect("error")
            .contains("unknown_delivery")
    );
    let bytes = serde_json::to_vec(&record).expect("encode released log shape");
    assert_eq!(
        serde_json::from_slice::<phux_plugin::run_log::RunRecord>(&bytes)
            .expect("read released enums"),
        record
    );
}

#[test]
fn busy_run_log_writers_do_not_hold_invocations_indefinitely() {
    let directory = tempfile::tempdir().expect("temp");
    let path = directory.path().join("runs.jsonl");
    let held = std::fs::File::create(&path).expect("log");
    held.lock().expect("hold writer lock");
    let record = phux_plugin::run_log::RunRecord::from_effect(
        "test.plugin",
        "probe",
        &EffectReply {
            id: 1,
            result: EffectResult::Cancelled {
                reason: "cancel".into(),
            },
        },
    )
    .expect("record");
    let start = std::time::Instant::now();
    let error =
        phux_plugin::run_log::record_at(&path, &record).expect_err("bounded lock contention");
    assert!(error.contains("busy"), "{error}");
    assert!(start.elapsed() < std::time::Duration::from_secs(5));
}

#[cfg(unix)]
#[test]
fn legacy_blocking_bridge_keeps_captured_output_and_run_logging() {
    let (directory, config) = super::session_runtime::fixture("exit 0");
    let mut request = super::session_runtime::request();
    request.action_id = "legacy".into();
    let log = directory.path().join("legacy-runs.jsonl");
    let output = phux_plugin::run_configured_action_blocking(&config, &request, log.clone())
        .expect("legacy run");
    assert_eq!(output.exit_code, Some(0));
    let records = phux_plugin::run_log::read(&log).expect("log");
    assert_eq!(records.len(), 1);
    assert!(records[0].succeeded());
    assert_eq!(records[0].stdout, output.stdout);
}
