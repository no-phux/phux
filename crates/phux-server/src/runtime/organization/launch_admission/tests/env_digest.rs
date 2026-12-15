//! Inherited-environment digest binding for raw archived-relaunch approvals.

use super::*;
use std::ffi::OsString;

fn large_inherited_env() -> Vec<(OsString, OsString)> {
    // >36 KiB across unsorted entries (typical nix/direnv shell exceeds 16 KiB).
    vec![
        (
            "NIX_PROFILES".into(),
            "/nix/var/nix/profiles/default".into(),
        ),
        ("NIX_CFLAGS_COMPILE".into(), "a".repeat(20 * 1024).into()),
        ("DIRENV_DIFF".into(), "b".repeat(16 * 1024).into()),
        ("PATH".into(), "/nix/store/demo/bin:/usr/bin:/bin".into()),
    ]
}

#[tokio::test(flavor = "current_thread")]
async fn large_inherited_env_prepares_approves_and_reproduces_exact_command()
-> Result<(), Box<dyn std::error::Error>> {
    local(async {
        let (ctx, resource, revision) = setup();
        let inherited = large_inherited_env();
        let inherited_bytes: usize = inherited.iter().map(|(k, v)| k.len() + v.len()).sum();
        assert!(inherited_bytes > 32 * 1024);
        phux_terminal_api::launch::inherit_on_this_thread(inherited.clone());

        let approval = prepared(&ctx, resource, revision);
        let serialized = serde_json::to_string(&approval)?;
        assert!(
            serialized.len() < phux_protocol::native_agent::MAX_NATIVE_PAYLOAD_BYTES,
            "proposal stayed bounded at {} bytes",
            serialized.len()
        );
        let digest = approval.execution[INHERITED_ENV_SHA256_FIELD]
            .as_str()
            .ok_or("missing inherited_env_sha256 string")?;
        assert_eq!(digest.len(), 64);
        assert!(
            digest
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        );
        let baseline_count = phux_terminal_api::launch::LaunchCommand::new("")
            .environment()
            .len();
        assert_eq!(
            approval.execution[INHERITED_ENV_COUNT_FIELD].as_u64(),
            Some(baseline_count as u64)
        );
        let exec_env = approval.execution["terminal"]["env"]
            .as_array()
            .ok_or("missing terminal env array")?;
        assert!(
            exec_env
                .iter()
                .any(|pair| pair[0] == "EXECUTABLE_INPUT" && pair[1] == "exact"),
            "explicit recipe env stays inline"
        );
        assert!(
            !exec_env.iter().any(|pair| pair[0] == "NIX_CFLAGS_COMPILE"),
            "inherited env is bound by digest, not embedded inline"
        );
        assert_eq!(
            approval.summary(),
            [
                "command: archived-untrusted-binary --exact",
                "folder: /",
                "environment: EXECUTABLE_INPUT=exact",
            ]
        );

        // Order of inherited env variables does not change the canonical proposal.
        let mut reversed = inherited;
        reversed.reverse();
        phux_terminal_api::launch::inherit_on_this_thread(reversed);
        let reordered = prepared(&ctx, resource, revision);
        assert_eq!(reordered, approval);

        // Server-side admitted LaunchSpec reproduces the exact LaunchCommand.
        let original_launch = ctx.state.with(|s| {
            let Some(LaunchSpec::Terminal(launch)) = s
                .org()
                .resource(&ow::core_resource_key(&resource))
                .and_then(|record| record.launch.as_ref())
            else {
                panic!("terminal launch");
            };
            launch.clone()
        });
        let expected_command = ctx
            .state
            .with(|s| crate::runtime::apps::terminal::launch::spec_command(s, &original_launch));
        let Ok(LaunchSpec::Terminal(admitted_launch)) = launch_from_execution(&approval.execution)
        else {
            return Err("expected an admitted terminal launch".into());
        };
        let actual_command = ctx
            .state
            .with(|s| crate::runtime::apps::terminal::launch::spec_command(s, &admitted_launch));
        assert_eq!(actual_command.get_argv(), expected_command.get_argv());
        assert_eq!(actual_command.get_cwd(), expected_command.get_cwd());
        assert_eq!(actual_command.environment(), expected_command.environment());

        let result = approve(&ctx, &approval);
        assert!(
            matches!(
                result,
                CommandResult::Accepted { .. } | CommandResult::OkWith(_)
            ),
            "{result:?}"
        );
        ctx.root_token.cancel();
        Ok(())
    })
    .await
}

#[test]
fn inherited_env_change_between_prepare_and_approve_is_rejected() {
    let (ctx, resource, revision) = setup();
    let baseline = large_inherited_env();
    phux_terminal_api::launch::inherit_on_this_thread(baseline.clone());
    let approval = prepared(&ctx, resource, revision);

    // 1. Mutate one byte of an inherited value.
    let mut mutated = baseline.clone();
    mutated[1].1 = format!("{}z", "a".repeat(20 * 1024 - 1)).into();
    phux_terminal_api::launch::inherit_on_this_thread(mutated);
    assert!(matches!(
        approve(&ctx, &approval),
        CommandResult::Refused(_)
    ));

    // 2. Add a new inherited variable.
    let mut added = baseline.clone();
    added.push(("LD_PRELOAD".into(), "/tmp/injected.so".into()));
    phux_terminal_api::launch::inherit_on_this_thread(added);
    assert!(matches!(
        approve(&ctx, &approval),
        CommandResult::Refused(_)
    ));

    // 3. Remove an inherited variable.
    let mut removed = baseline.clone();
    removed.pop();
    phux_terminal_api::launch::inherit_on_this_thread(removed);
    assert!(matches!(
        approve(&ctx, &approval),
        CommandResult::Refused(_)
    ));

    // 4. Restore baseline, but tamper with digest or count in the approval payload.
    phux_terminal_api::launch::inherit_on_this_thread(baseline);
    let mut bad_digest = approval.clone();
    bad_digest.execution[INHERITED_ENV_SHA256_FIELD] = serde_json::json!("0".repeat(64));
    assert!(matches!(
        approve(&ctx, &bad_digest),
        CommandResult::Refused(_)
    ));

    let mut bad_count = approval;
    bad_count.execution[INHERITED_ENV_COUNT_FIELD] = serde_json::json!(999);
    assert!(matches!(
        approve(&ctx, &bad_count),
        CommandResult::Refused(_)
    ));

    assert!(ctx.state.with(|s| {
        s.org()
            .receipt(&ow::core_operation(&operation(61)))
            .is_none()
    }));
}

#[test]
fn explicit_recipe_var_matching_inherited_value_stays_explicit() -> Result<(), &'static str> {
    let (ctx, resource, revision) = setup();
    phux_terminal_api::launch::inherit_on_this_thread(vec![
        ("EXECUTABLE_INPUT".into(), "exact".into()),
        ("OTHER_INHERITED".into(), "value".into()),
    ]);
    let approval = prepared(&ctx, resource, revision);
    let exec_env = approval.execution["terminal"]["env"]
        .as_array()
        .ok_or("missing terminal env array")?;
    assert!(
        exec_env
            .iter()
            .any(|pair| pair[0] == "EXECUTABLE_INPUT" && pair[1] == "exact"),
        "recipe-owned env var must stay inline even when inherited has the same value"
    );
    // Baseline includes EXECUTABLE_INPUT (which the recipe also names, so it
    // stays explicit) plus OTHER_INHERITED and phux's default pane identity.
    let expected_inherited = phux_terminal_api::launch::LaunchCommand::new("")
        .environment()
        .len()
        - 1;
    assert_eq!(
        approval.execution[INHERITED_ENV_COUNT_FIELD].as_u64(),
        Some(expected_inherited as u64)
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn non_utf8_inherited_env_is_still_refused() {
    use std::os::unix::ffi::OsStringExt as _;

    let (ctx, resource, revision) = setup();
    phux_terminal_api::launch::inherit_on_this_thread(vec![(
        "NON_UTF8".into(),
        OsString::from_vec(vec![0xff, 0xfe]),
    )]);
    assert!(matches!(
        prepare(&ctx, operation(61), resource, revision),
        CommandResult::Refused(_)
    ));
}
