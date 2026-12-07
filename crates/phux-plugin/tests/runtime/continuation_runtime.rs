use super::session_runtime::{fixture, request};
use phux_plugin::catalog::{CatalogSnapshot, Contribution, ContributionId, ContributionKind};
use phux_plugin::wire::{
    self, Capability, ChildMessage, Effect, EffectReply, EffectResult, EffectValue, HostMessage,
};
use phux_plugin::{SessionOutcome, start_action_session};
use std::collections::BTreeSet;
use std::time::Duration;

#[tokio::test]
async fn complete_closes_the_actual_stdin_descriptor_before_waiting_for_exit() {
    let (_directory, config) = fixture(
        "read hello; printf '%s\\n' '{\"type\":\"complete\"}'; cat >/dev/null; printf 'observed stdin EOF' >&2",
    );
    let mut session = start_action_session(&config, &request(), &[]).expect("start");
    let output = session.finish().await.expect("completion");
    assert_eq!(output.outcome, SessionOutcome::Completed, "{output:?}");
    assert!(output.diagnostics.contains("observed stdin EOF"));
}

#[tokio::test]
async fn same_plugin_invocations_have_private_distinct_couriers_pinned_until_owner_drop() {
    let (directory, config) = fixture(
        r#"
set -eu
read -r hello
printf '%s\n' "$hello" >&2
printf '%s' "$PHUX_PLUGIN_INVOCATION" > "$PHUX_PLUGIN_INVOCATION/identity"
printf '%s' '{"pane":"worker/@7","session":"captured"}' > "$PHUX_PLUGIN_INVOCATION/facts.next"
mv "$PHUX_PLUGIN_INVOCATION/facts.next" "$PHUX_PLUGIN_INVOCATION/facts.json"
printf '%s\n' '{"type":"complete"}'
cat >/dev/null
"#,
    );
    let mut first = start_action_session(&config, &request(), &[]).expect("first");
    let mut second = start_action_session(&config, &request(), &[]).expect("second");
    let a = first.invocation_path().to_path_buf();
    let b = second.invocation_path().to_path_buf();
    assert_ne!(a, b);
    let state = phux_plugin::paths::default_plugin_state_dir("test.stdio");
    assert!(!a.starts_with(&state) && !a.starts_with(directory.path()));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(
            std::fs::metadata(&a)
                .expect("private directory")
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
    }
    for (session, path) in [(&mut first, &a), (&mut second, &b)] {
        let output = session.finish().await.expect("completed worker");
        assert_eq!(output.outcome, SessionOutcome::Completed, "{output:?}");
        let hello: serde_json::Value =
            serde_json::from_str(output.diagnostics.trim()).expect("hello");
        assert_eq!(hello["invocation_path"], path.to_string_lossy().as_ref());
        assert_eq!(
            std::fs::read_to_string(path.join("identity")).expect("env courier"),
            path.to_string_lossy()
        );
        assert!(
            std::fs::read(path.join("facts.json"))
                .expect("atomic facts")
                .len()
                <= wire::MAX_PRESENTATION_BYTES
        );
        assert!(session.is_retired());
        assert!(path.is_dir(), "adapter still pins its presentation courier");
    }
    drop(first);
    assert!(!a.exists());
    assert!(b.is_dir(), "cleanup cannot remove another invocation");
    drop(second);
    assert!(!b.exists());
    assert!(
        state.is_dir(),
        "ephemeral cleanup cannot remove persistent state"
    );
}

#[tokio::test]
async fn dropping_a_running_session_cleans_its_courier_after_owned_worker_retirement() {
    let (_directory, config) = fixture(
        "read hello; printf '%s\\n' '{\"type\":\"request\",\"id\":1,\"effect\":{\"effect\":\"notify\",\"message\":\"ready\"}}'; read reply; sleep 30",
    );
    let mut session =
        start_action_session(&config, &request(), &[Capability::ClientNotify]).expect("start");
    session.next_request().await.expect("running");
    let path = session.invocation_path().to_path_buf();
    drop(session);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while path.exists() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "owned courier not cleaned"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

#[tokio::test]
async fn stderr_written_before_a_timeout_remains_inspectable() {
    let (_directory, config) = fixture(
        "read hello; printf 'important failure detail\\n' >&2; printf '%s\\n' '{\"type\":\"request\",\"id\":1,\"effect\":{\"effect\":\"notify\",\"message\":\"ready\"}}'; read reply; sleep 30",
    );
    let mut invocation = request();
    invocation.timeout = Some(Duration::from_secs(1));
    let mut session =
        start_action_session(&config, &invocation, &[Capability::ClientNotify]).expect("start");
    session.next_request().await.expect("child ready");
    let output = session.finish().await.expect("timeout cleanup");
    assert_eq!(output.outcome, SessionOutcome::TimedOut);
    assert!(output.diagnostics.contains("important failure detail"));
}

#[test]
fn blocking_cancellation_reaps_the_direct_child_before_completion() {
    let (_directory, config) = fixture(
        "read hello; printf '%s' \"$$\" > \"$PHUX_PLUGIN_INVOCATION/owned.pid\"; printf '%s\\n' '{\"type\":\"request\",\"id\":1,\"effect\":{\"effect\":\"notify\",\"message\":\"ready\"}}'; read reply; sleep 30",
    );
    let mut session = phux_plugin::start_action_session_blocking(
        &config,
        &request(),
        &[Capability::ClientNotify],
    )
    .expect("blocking session");
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while session.try_next_request().is_err() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    let pid = std::fs::read_to_string(session.invocation_path().join("owned.pid"))
        .expect("recorded owned PID");
    session.cancel();
    let result = loop {
        if let Ok(result) = session.try_finish() {
            break result;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(result.outcome, SessionOutcome::Cancelled);
    let observed = std::process::Command::new("ps")
        .args(["-p", pid.trim(), "-o", "stat="])
        .output()
        .expect("inspect recorded child PID");
    assert!(
        String::from_utf8_lossy(&observed.stdout).trim().is_empty(),
        "direct child must be reaped, not a zombie"
    );
}

#[tokio::test]
async fn path_and_screen_reads_are_typed_frontend_requests_not_local_filesystem_operations() {
    let (_directory, config) = fixture(
        r#"
read hello
printf '%s\n' '{"type":"request","id":1,"effect":{"effect":"list_paths","query":"src"}}'
read -r reply
printf '%s\n' "$reply" >&2
printf '%s\n' '{"type":"request","id":2,"effect":{"effect":"read_screen"}}'
read -r reply
printf '%s\n' "$reply" >&2
printf '%s\n' '{"type":"complete"}'
"#,
    );
    let mut session = start_action_session(
        &config,
        &request(),
        &[Capability::PathsRead, Capability::PanesRead],
    )
    .expect("start");
    let paths = session
        .next_request()
        .await
        .expect("authorized host search owned by frontend");
    assert_eq!(
        paths.effect,
        Effect::ListPaths {
            query: "src".into()
        }
    );
    session
        .reply(EffectReply {
            id: paths.id,
            result: EffectResult::Success {
                value: EffectValue::Paths {
                    paths: vec!["src/a.rs".into()],
                    truncated: true,
                },
            },
        })
        .await
        .expect("paths reply");
    let screen = session
        .next_request()
        .await
        .expect("authorized observe owned by frontend");
    assert_eq!(screen.effect, Effect::ReadScreen);
    session
        .reply(EffectReply {
            id: screen.id,
            result: EffectResult::Success {
                value: EffectValue::Screen {
                    text: "captured execution".into(),
                    truncated: false,
                },
            },
        })
        .await
        .expect("screen reply");
    let output = session.finish().await.expect("completion");
    assert_eq!(output.outcome, SessionOutcome::Completed, "{output:?}");
    let replies: Vec<serde_json::Value> = output
        .diagnostics
        .lines()
        .map(|line| serde_json::from_str(line).expect("reply"))
        .collect();
    assert_eq!(replies[0]["result"]["value"]["kind"], "paths");
    assert_eq!(replies[1]["result"]["value"]["kind"], "screen");
}

fn assert_read_frame_fits(value: EffectValue) {
    value.validate_bounds().expect("semantic bounds");
    let reply = HostMessage::Reply(EffectReply {
        id: 128,
        result: EffectResult::Success { value },
    });
    assert!(
        serde_json::to_vec(&reply)
            .expect("worst escaped reply")
            .len()
            <= wire::MAX_FRAME_BYTES
    );
}

#[test]
fn public_read_bounds_fit_frames_even_with_sixfold_json_escaping() {
    let paths = (0..wire::MAX_PATHS)
        .map(|index| format!("{index:03}{}", "\u{1}".repeat(61)))
        .collect();
    assert_eq!(wire::MAX_PATHS * 64, wire::MAX_PATH_TOTAL_BYTES);
    assert_read_frame_fits(EffectValue::Paths {
        paths,
        truncated: true,
    });
    assert_read_frame_fits(EffectValue::Screen {
        text: "\u{1}".repeat(wire::MAX_SCREEN_BYTES),
        truncated: true,
    });
}

#[test]
fn malformed_and_excessive_read_values_and_unknown_fields_are_rejected() {
    for paths in [
        vec![String::new()],
        vec!["bad\0path".into()],
        vec!["same".into(), "same".into()],
        vec!["x".repeat(wire::MAX_PATH_BYTES + 1)],
        (0..=wire::MAX_PATHS)
            .map(|index| index.to_string())
            .collect(),
        (0..9)
            .map(|index| format!("{index}{}", "x".repeat(1000)))
            .collect(),
    ] {
        assert!(
            EffectValue::Paths {
                paths,
                truncated: true
            }
            .validate_bounds()
            .is_err()
        );
    }
    assert!(
        EffectValue::Screen {
            text: "x".repeat(wire::MAX_SCREEN_BYTES + 1),
            truncated: true
        }
        .validate_bounds()
        .is_err()
    );
    for frame in [
        r#"{"type":"request","id":1,"effect":{"effect":"read_screen","socket":"/owner"}}"#,
        r#"{"type":"request","id":1,"effect":{"effect":"list_paths","query":"src","cwd":"/replacement"}}"#,
    ] {
        assert!(serde_json::from_str::<ChildMessage>(frame).is_err());
    }
    for value in [
        r#"{"kind":"paths","paths":[],"truncated":false,"socket":"/owner"}"#,
        r#"{"kind":"screen","text":"x","truncated":false,"client":7}"#,
        r#"{"kind":"paths","paths":[]}"#,
        r#"{"kind":"screen","text":"x","truncated":0}"#,
    ] {
        assert!(serde_json::from_str::<EffectValue>(value).is_err());
    }
}

#[tokio::test]
async fn excessive_queries_and_screen_replies_fail_at_runtime_before_delivery() {
    let frame = serde_json::json!({"type":"request","id":1,"effect":{"effect":"list_paths","query":"q".repeat(wire::MAX_PATH_QUERY_BYTES + 1)}});
    let (_directory, config) =
        fixture(&format!("read hello; printf '%s\\n' '{frame}'; read reply"));
    let mut session =
        start_action_session(&config, &request(), &[Capability::PathsRead]).expect("start");
    let output = session.finish().await.expect("query rejection");
    assert_eq!(output.outcome, SessionOutcome::Failed);
    assert!(output.diagnostics.contains("path query exceeds limit"));
    assert!(session.try_next_request().is_err());

    let (_directory, config) = super::session_runtime::fixture_with_reply_probe(
        "read hello; printf '%s\\n' '{\"type\":\"request\",\"id\":1,\"effect\":{\"effect\":\"read_screen\"}}'",
        "leaked",
    );
    let mut session =
        start_action_session(&config, &request(), &[Capability::PanesRead]).expect("start");
    session.next_request().await.expect("observe");
    session
        .reply(EffectReply {
            id: 1,
            result: EffectResult::Success {
                value: EffectValue::Screen {
                    text: "x".repeat(wire::MAX_SCREEN_BYTES + 1),
                    truncated: true,
                },
            },
        })
        .await
        .expect("owned reply");
    let output = session.finish().await.expect("reply rejection");
    assert_eq!(output.outcome, SessionOutcome::Failed);
    assert!(
        output
            .diagnostics
            .contains("screen text exceeds byte limit")
    );
    assert!(!output.diagnostics.contains("leaked"));
}

#[test]
fn equal_local_ids_across_kinds_are_valid_and_distinct() {
    let (directory, config) = fixture("exit 0");
    let manifest = directory.path().join("phux-plugin.toml");
    let mut source = std::fs::read_to_string(&manifest).expect("manifest");
    source.push_str("\n[[panes]]\nid = 'probe'\ntitle = 'Probe pane'\ncommand = ['cat']\n[[profiles]]\nid = 'probe'\ntitle = 'Probe profile'\nactions = ['probe']\n");
    std::fs::write(&manifest, source).expect("cross-kind fixture");
    let snapshot = CatalogSnapshot::load(&config, 1).expect("snapshot");
    assert!(!snapshot.has_errors());
    let identities: BTreeSet<_> = snapshot
        .entries
        .iter()
        .map(|entry| entry.id.clone())
        .collect();
    assert_eq!(identities.len(), snapshot.entries.len());
    assert!(identities.contains(&ContributionId::action("test.stdio", "probe")));
    assert!(identities.contains(&ContributionId::new(
        ContributionKind::Pane,
        "test.stdio",
        "probe"
    )));
    assert!(identities.contains(&ContributionId::new(
        ContributionKind::Profile,
        "test.stdio",
        "probe"
    )));
}

#[tokio::test]
async fn profiles_with_platform_excluded_dependencies_are_not_advertised_or_copied() {
    let (directory, config) = fixture("exit 0");
    let manifest = directory.path().join("phux-plugin.toml");
    let mut source = std::fs::read_to_string(&manifest).expect("manifest");
    source.push_str(
        r#"
[[actions]]
id = "hidden"
title = "Hidden"
platforms = []
command = ["true"]
[[panes]]
id = "hidden"
title = "Hidden"
platforms = []
command = ["cat"]
[[profiles]]
id = "blocked"
title = "Blocked"
actions = ["hidden"]
[[profiles.panes]]
id = "role"
pane = "hidden"
role = "assistant"
[[profiles]]
id = "working"
title = "Working"
actions = ["probe"]
"#,
    );
    std::fs::write(&manifest, source).expect("platform fixture");
    let snapshot = CatalogSnapshot::load(&config, 2).expect("snapshot");
    assert!(
        !snapshot.has_errors(),
        "normal platform exclusions are availability, not corruption"
    );
    assert!(
        snapshot
            .entries
            .iter()
            .all(|entry| entry.id.local != "blocked" && entry.id.local != "hidden")
    );
    assert!(snapshot.entries.iter().any(|entry| matches!(&entry.contribution, Contribution::Profile(profile) if profile.id == "working")));
    assert!(snapshot.manifests[0].panes.is_empty());
    assert!(
        snapshot.manifests[0]
            .actions
            .iter()
            .all(|action| action.id != "hidden")
    );
    assert_eq!(snapshot.manifests[0].profiles.len(), 1);
    let row = &snapshot.rows[0];
    assert!(row.unavailable_contributions.contains(&ContributionId::new(
        ContributionKind::Profile,
        "test.stdio",
        "blocked"
    )));
    assert!(
        row.diagnostics
            .iter()
            .any(|reason| reason.contains("profile \"blocked\"")
                && reason.contains("action \"hidden\"")
                && reason.contains("pane \"hidden\""))
    );
    let mut invocation = request();
    invocation.action_id = "hidden".into();
    assert!(matches!(
        phux_plugin::run_configured_action(&config, &invocation).await,
        Err(phux_plugin::PluginActionError::UnsupportedPlatform)
    ));
}
