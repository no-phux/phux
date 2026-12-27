//! A user-started 1Password provider, and local-only secret environment injection.

#[cfg(test)]
mod tests {

    use super::*;
    use std::ffi::OsStr;
    use std::os::unix::fs::PermissionsExt;

    fn request(references: Vec<String>) -> CredentialRequest {
        CredentialRequest {
            provider: "test".into(),
            references,
            purpose: "test fixture".into(),
        }
    }

    fn fake_op(body: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().expect("fixture directory");
        let path = dir.path().join("op");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("fixture executable");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700))
            .expect("executable permissions");
        (dir, path)
    }

    #[tokio::test]
    async fn fixed_read_arguments_and_desktop_environment() {
        let (_dir, op) = fake_op(
            r#"
            [ "$#" = 4 ] || exit 1
            [ "$1" = read ] && [ "$2" = --no-newline ] && [ "$3" = -- ] || exit 1
            [ "$4" = 'op://vault/item/field name' ] || exit 1
            [ "$OP_BIOMETRIC_UNLOCK_ENABLED" = true ] || exit 1
            printf fixture
        "#,
        );
        let request = request(vec!["op://vault/item/field name".into()]);
        let values = resolve(&request, None, &op)
            .await
            .expect("bounded fake read");
        assert_eq!(values.0, ["fixture"]);
        let command = op_command(Path::new("op"), Some("my-account"), &request.references[0]);
        assert_eq!(
            command.as_std().get_args().collect::<Vec<_>>(),
            [
                "read",
                "--no-newline",
                "--account",
                "my-account",
                "--",
                "op://vault/item/field name"
            ]
            .map(OsStr::new)
        );
        let op_env: Vec<_> = command
            .as_std()
            .get_envs()
            .filter(|(key, _)| key.to_string_lossy().starts_with("OP_"))
            .collect();
        assert_eq!(
            op_env,
            [(
                OsStr::new("OP_BIOMETRIC_UNLOCK_ENABLED"),
                Some(OsStr::new("true"))
            )]
        );
    }

    #[tokio::test]
    async fn provider_failures_never_return_partial_or_unbounded_values() {
        let (_dir, op) = fake_op("printf secret-on-stdout; printf secret-on-stderr >&2; exit 1");
        let input = request(vec!["op://vault/item/field".into()]);
        assert!(resolve(&input, None, &op).await.is_err());
        let (_dir, op) = fake_op("head -c 65537 /dev/zero | tr '\\000' x");
        assert!(resolve(&input, None, &op).await.is_err());
        let (_dir, op) = fake_op("head -c 65536 /dev/zero | tr '\\000' x");
        let input = request(vec!["op://vault/item/field".into(); 3]);
        assert!(resolve(&input, None, &op).await.is_err());
    }

    #[tokio::test]
    async fn malformed_and_partial_provider_output_is_not_delivered() {
        let input = request(vec!["op://vault/item/field".into()]);
        for body in ["printf '\\000'", "printf '\\377'"] {
            let (_dir, op) = fake_op(body);
            assert!(resolve(&input, None, &op).await.is_err());
        }
        let (_dir, op) = fake_op("[ \"$4\" = op://vault/item/first ] || exit 1; printf fixture");
        let input = request(vec![
            "op://vault/item/first".into(),
            "op://vault/item/second".into(),
        ]);
        assert!(resolve(&input, None, &op).await.is_err());
    }

    #[tokio::test]
    async fn provider_reads_are_cancellable_and_use_a_bounded_deadline() {
        let (dir, op) = fake_op("printf '%s' \"$$\" > \"$0.pid\"; exec sleep 3600");
        let input = request(vec!["op://vault/item/field".into()]);
        assert!(
            tokio::time::timeout(
                Duration::from_millis(500),
                read_references(&input, None, &op)
            )
            .await
            .is_err()
        );
        let pid = std::fs::read_to_string(dir.path().join("op.pid"))
            .expect("the owned provider child recorded its pid");
        tokio::time::timeout(Duration::from_secs(2), async {
            while std::process::Command::new("/bin/kill")
                .args(["-0", &pid])
                .stderr(Stdio::null())
                .status()
                .expect("probe the recorded provider pid")
                .success()
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("cancelled provider child is killed and reaped");
    }

    #[test]
    fn environment_mapping_rejects_bad_or_duplicate_names() {
        for assignments in [
            vec![],
            vec!["missing".into()],
            vec!["1TOKEN=op://v/i/f".into()],
            vec!["A=op://v/i/f".into(); 2],
        ] {
            assert!(parse_assignments(&assignments).is_err());
        }
        assert!(parse_assignments(&["TOKEN_1=op://vault/item/field".into()]).is_ok());
    }

    #[test]
    fn consumer_receives_only_environment_values_and_preserves_status() {
        let argv = [
            "/bin/sh",
            "-c",
            "test -n \"$PHUX_TEST_CREDENTIAL\" || exit 1; exit 37",
        ]
        .map(OsString::from);
        let env = vec![(
            "PHUX_TEST_CREDENTIAL".into(),
            "op://vault/item/field".into(),
        )];
        let mut command =
            injected_command(&argv, &env, SecretValues(vec!["fixture".into()])).expect("injection");
        assert!(!command.get_args().any(|arg| arg == "fixture"));
        assert_eq!(
            exit_status(command.status().expect("consumer exit")),
            ExitCode::from(37)
        );
        assert!(injected_command(&argv, &env, SecretValues(vec![])).is_err());
        assert!(injected_command(&argv, &env, SecretValues(vec!["a\0b".into()])).is_err());
    }

    #[test]
    fn signaled_consumer_uses_the_shell_exit_status_convention() {
        let status = std::process::Command::new("/bin/sh")
            .args(["-c", "kill -TERM $$"])
            .status()
            .expect("self-signaling consumer");
        assert_eq!(exit_status(status), ExitCode::from(143));
    }
}
