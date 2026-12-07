use phux_plugin::wire::{Capability, Effect, EffectReply, EffectResult, EffectValue};
use phux_plugin::{
    ActionContext, ActionSession, ActionSource, ActionTarget, PluginActionRequest, SessionOutcome,
    SessionOutput, start_action_session, start_action_session_blocking,
};
use std::path::PathBuf;
use std::time::Duration;

const CAPABILITIES: &[Capability] = &[
    Capability::ClientPick,
    Capability::ClientInput,
    Capability::PanesRead,
    Capability::PathsRead,
    Capability::PanesFocus,
    Capability::PanesResize,
    Capability::PanesOpen,
    Capability::PanesClose,
    Capability::PanesPaste,
    Capability::ClientNotify,
];

pub(super) fn fixture(script: &str) -> (tempfile::TempDir, PathBuf) {
    let directory = tempfile::tempdir().expect("fixture");
    let root = directory.path();
    std::fs::write(root.join("probe.sh"), script).expect("script");
    std::fs::write(root.join("phux-plugin.toml"), r#"
id = "test.stdio"
name = "Stdio"
version = "0.1.0"
min_phux_version = "0.0.2"
[[actions]]
id = "probe"
title = "Probe"
protocol = "stdio-v1"
shortcut = "ctrl+alt+f"
capabilities = ["client.pick", "client.input", "panes.read", "paths.read", "panes.focus", "panes.resize", "panes.open", "panes.close", "panes.paste", "client.notify"]
command = ["/bin/sh", "probe.sh"]
[[actions]]
id = "legacy"
title = "Legacy"
command = ["/bin/sh", "-c", 'printf "%s" "$PHUX_PLUGIN_STATE"']
"#).expect("manifest");
    let config = root.join("config.toml");
    std::fs::write(&config, "[[plugins]]\nmanifest = 'phux-plugin.toml'\n").expect("config");
    (directory, config)
}

fn reply_probe(marker: &str) -> String {
    let marker = marker.replace('\'', "'\\''");
    // `read; printf` also reports empty EOF. Observe one byte (including NUL)
    // without requiring a complete line or the writer to close first.
    format!("if [ -n \"$(od -An -N 1 -t u1)\" ]; then printf '%s' '{marker}' >&2; fi")
}

pub(super) fn fixture_with_reply_probe(script: &str, marker: &str) -> (tempfile::TempDir, PathBuf) {
    fixture(&format!("{script}\n{}", reply_probe(marker)))
}

#[tokio::test]
async fn reply_probe_distinguishes_eof_from_complete_partial_and_binary_delivery() {
    use std::process::Stdio;
    use tokio::io::AsyncWriteExt;

    const MARKER: &str = "reply's observed";
    for (name, bytes) in [
        ("EOF", b"".as_slice()),
        ("complete", b"{}\n"),
        ("partial", b"{"),
        ("whitespace", b" "),
        ("newline", b"\n"),
        ("NUL", b"\0"),
        ("backslash", b"\\"),
    ] {
        let mut child = tokio::process::Command::new("/bin/sh")
            .args(["-c", &reply_probe(MARKER)])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .expect("probe");
        let mut input = child.stdin.take();
        input
            .as_mut()
            .expect("input pipe")
            .write_all(bytes)
            .await
            .expect("probe input");
        if bytes.is_empty() {
            drop(input.take());
        }
        // Nonempty controls retain the open writer: one byte must be enough
        // to report delivery without waiting for a newline or EOF.
        let output = tokio::time::timeout(Duration::from_secs(5), child.wait_with_output())
            .await
            .expect("probe completes without input EOF")
            .expect("probe output");
        drop(input);
        assert!(output.status.success(), "{name}: {output:?}");
        let expected = if bytes.is_empty() {
            b"".as_slice()
        } else {
            MARKER.as_bytes()
        };
        assert_eq!(output.stderr, expected, "{name}");
    }
}

pub(super) fn request() -> PluginActionRequest {
    PluginActionRequest {
        plugin_id: "test.stdio".into(),
        action_id: "probe".into(),
        timeout: Some(Duration::from_secs(10)),
        cwd: None,
        context: ActionContext::observed(
            ActionSource::TuiKey,
            Some(19),
            ActionTarget {
                resource_handle: Some("worker/@7".into()),
                instance: Some("original".into()),
                ..Default::default()
            },
        ),
    }
}

async fn finish(session: &mut ActionSession) -> SessionOutput {
    tokio::time::timeout(Duration::from_secs(15), session.finish())
        .await
        .expect("bounded completion")
        .expect("worker result")
}

#[tokio::test]
async fn hello_and_correlated_replies_preserve_captured_context_and_scrub_authority() {
    let (_directory, config) = fixture(
        r#"
set -eu
IFS= read -r hello
printf '%s\n' "$hello" >&2
test "$PHUX_SOCKET" = /dev/null/phux-action.sock
test -z "${PHUX_TERMINAL_ID-}${PHUX_WS_TOKENS-}${PHUX_WS_TLS_KEY-}"
test -d "$PHUX_PLUGIN_STATE"
printf '%s\n' '{"type":"request","id":1,"effect":{"effect":"pick","title":"Files","items":[{"id":"a","label":"a.rs"}]}}'
IFS= read -r reply
printf '%s\n' "$reply" >&2
printf '%s\n' '{"type":"request","id":2,"effect":{"effect":"paste","text":"src/a.rs"}}'
IFS= read -r reply
printf '%s\n' "$reply" >&2
printf '%s\n' '{"type":"complete","message":"done"}'
"#,
    );
    let captured = request();
    let mut session = start_action_session(&config, &captured, CAPABILITIES).expect("start");
    let first = session.next_request().await.expect("pick");
    assert_eq!(first.id, 1);
    assert!(matches!(first.effect, Effect::Pick { .. }));
    session
        .reply(EffectReply {
            id: 1,
            result: EffectResult::Success {
                value: EffectValue::Pick { id: "a".into() },
            },
        })
        .await
        .expect("reply");
    let second = session.next_request().await.expect("paste");
    assert_eq!(second.id, 2);
    assert_eq!(
        second.effect,
        Effect::Paste {
            text: "src/a.rs".into()
        }
    );
    session
        .reply(EffectReply {
            id: 2,
            result: EffectResult::UnknownDelivery {
                reason: "acknowledgement lost; do not retry".into(),
            },
        })
        .await
        .expect("reply");
    let output = finish(&mut session).await;
    assert_eq!(output.outcome, SessionOutcome::Completed, "{output:?}");
    assert_eq!(output.message, "done");
    let lines: Vec<serde_json::Value> = output
        .diagnostics
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    assert_eq!(
        lines[0]["context"],
        serde_json::to_value(&captured.context).expect("context")
    );
    assert_eq!(lines[0]["capabilities"].as_array().expect("caps").len(), 10);
    assert_eq!(lines[1]["result"]["value"]["id"], "a");
    assert_eq!(lines[2]["result"]["status"], "unknown_delivery");
    assert_eq!(
        lines[0]["state_path"],
        phux_plugin::paths::default_plugin_state_dir("test.stdio")
            .to_string_lossy()
            .as_ref()
    );
}

#[tokio::test]
async fn unsupported_headless_effects_are_explicit_and_never_forwarded() {
    let (_directory, config) = fixture(
        r#"
read -r hello
printf '%s\n' '{"type":"request","id":1,"effect":{"effect":"read_panes"}}'
read -r reply
printf '%s\n' "$reply" >&2
printf '%s\n' '{"type":"complete"}'
"#,
    );
    let mut session = start_action_session(&config, &request(), &[]).expect("start");
    let output = finish(&mut session).await;
    assert_eq!(output.outcome, SessionOutcome::Completed, "{output:?}");
    assert!(output.diagnostics.contains("unsupported"));
    assert!(session.try_next_request().is_err());
    let error = phux_plugin::run_configured_action(&config, &request())
        .await
        .expect_err("headless capture must refuse stdio");
    assert!(matches!(
        error,
        phux_plugin::PluginActionError::ClientOnlyUnsupported
    ));
}

#[tokio::test]
async fn legacy_action_and_dialogue_share_persistent_identity_without_package_local_state() {
    let (directory, config) = fixture("exit 0");
    let mut legacy = request();
    legacy.action_id = "legacy".into();
    let output = phux_plugin::run_configured_action(&config, &legacy)
        .await
        .expect("legacy");
    assert_eq!(output.exit_code, Some(0));
    let state = phux_plugin::paths::default_plugin_state_dir("test.stdio");
    assert_eq!(output.stdout, state.to_string_lossy());
    assert!(!state.starts_with(directory.path()));
    assert!(state.is_dir());
}

async fn fails(script: &str, reason: &str) {
    let (_directory, config) = fixture(script);
    let mut session = start_action_session(&config, &request(), CAPABILITIES).expect("start");
    let output = finish(&mut session).await;
    assert_eq!(output.outcome, SessionOutcome::Failed, "{output:?}");
    assert!(
        output.diagnostics.contains(reason),
        "expected {reason:?} in {output:?}"
    );
}

#[tokio::test]
async fn malformed_unknown_duplicate_and_trailing_frames_fail_closed() {
    fails("read hello; printf 'not-json\\n'", "invalid stdio-v1 frame").await;
    fails(
        "read hello; printf '%s\\n' '{\"type\":\"invented\"}'",
        "unknown variant",
    )
    .await;
    fails("read hello; printf '%s\\n' '{\"type\":\"request\",\"id\":1,\"id\":1,\"effect\":{\"effect\":\"read_panes\"}}'", "duplicate field").await;
    fails(
        "read hello; printf '%s\\n' '{\"type\":\"complete\"}' '{\"type\":\"complete\"}'",
        "unexpected frame after complete",
    )
    .await;
    fails(
        "read hello; printf '%s' '{\"type\":\"complete\"}'",
        "unterminated JSON line",
    )
    .await;
    fails("read hello; printf '%s\\n' '{\"type\":\"request\",\"id\":2,\"effect\":{\"effect\":\"read_panes\"}}'", "IDs must be sequential").await;
}

#[tokio::test]
async fn oversized_stdout_and_stderr_fail_with_bounded_diagnostics() {
    fails(
        "read hello; head -c 70000 /dev/zero | tr '\\000' x; printf '\\n'",
        "limit exceeded",
    )
    .await;
    fails(
        "read hello; head -c 70000 /dev/zero >&2; sleep 30",
        "stderr exceeds diagnostic limit",
    )
    .await;
}

#[tokio::test]
async fn duplicate_request_after_a_reply_is_rejected() {
    let (_directory, config) = fixture(
        r#"
read hello
printf '%s\n' '{"type":"request","id":1,"effect":{"effect":"notify","message":"one"}}'
read reply
printf '%s\n' '{"type":"request","id":1,"effect":{"effect":"notify","message":"duplicate"}}'
read reply
"#,
    );
    let mut session = start_action_session(&config, &request(), CAPABILITIES).expect("start");
    assert_eq!(session.next_request().await.expect("request").id, 1);
    session
        .reply(EffectReply {
            id: 1,
            result: EffectResult::Success {
                value: EffectValue::Notified,
            },
        })
        .await
        .expect("reply");
    let output = finish(&mut session).await;
    assert_eq!(output.outcome, SessionOutcome::Failed);
    assert!(output.diagnostics.contains("IDs must be sequential"));
}

#[tokio::test]
async fn pending_pipeline_and_wrong_reply_correlation_fail_closed() {
    fails("read hello; printf '%s\\n' '{\"type\":\"request\",\"id\":1,\"effect\":{\"effect\":\"read_panes\"}}' '{\"type\":\"complete\"}'; sleep 30", "pipelined").await;
    let (_directory, config) = fixture(
        "read hello; printf '%s\\n' '{\"type\":\"request\",\"id\":1,\"effect\":{\"effect\":\"read_panes\"}}'; read reply",
    );
    let mut session = start_action_session(&config, &request(), CAPABILITIES).expect("start");
    session.next_request().await.expect("request");
    session
        .reply(EffectReply {
            id: 9,
            result: EffectResult::Stale {
                reason: "replaced".into(),
            },
        })
        .await
        .expect("reply");
    let output = finish(&mut session).await;
    assert_eq!(output.outcome, SessionOutcome::Failed);
    assert!(output.diagnostics.contains("correlation ID mismatch"));
}

#[test]
fn sync_bridge_polls_owned_data_without_a_ui_or_runtime_borrow() {
    let (_directory, config) = fixture(
        "read hello; printf '%s\\n' '{\"type\":\"request\",\"id\":1,\"effect\":{\"effect\":\"input\",\"title\":\"Name\"}}'; read reply; printf '%s\\n' \"$reply\" >&2; printf '%s\\n' '{\"type\":\"complete\"}'",
    );
    let mut session =
        start_action_session_blocking(&config, &request(), CAPABILITIES).expect("bridge");
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    loop {
        assert!(
            std::time::Instant::now() < deadline,
            "bounded bridge completion"
        );
        if let Ok(request) = session.try_next_request() {
            assert!(matches!(request.effect, Effect::Input { .. }));
            session
                .try_reply(EffectReply {
                    id: request.id,
                    result: EffectResult::Cancelled {
                        reason: "user escaped".into(),
                    },
                })
                .expect("reply");
        }
        if let Ok(output) = session.try_finish() {
            assert_eq!(output.outcome, SessionOutcome::Completed, "{output:?}");
            assert!(output.diagnostics.contains("cancelled"));
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}
