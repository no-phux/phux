//! Foreground, live-only reactions to the pane watch stream.

use std::ffi::OsString;
use std::time::Duration;

mod handler;

pub(crate) const HANDLER_TIMEOUT: Duration = Duration::from_secs(30);

/// Run it with one line on its standard input.
pub(crate) async fn handle(
    argv: &[OsString],
    mut line: String,
    timeout: Duration,
) -> Result<(), String> {
    let Some((program, arguments)) = argv.split_first() else {
        return Err("missing handler executable".to_owned());
    };
    line.push('\n');
    let result = tokio::time::timeout(timeout, handler::invoke(program, arguments, &line)).await;
    match result {
        Ok(Ok(status)) if status.success() => Ok(()),
        Ok(Ok(status)) => Err(format!("handler failed: {status}")),
        Ok(Err(err)) => Err(format!("could not run handler: {err}")),
        Err(_) => Err(format!("handler timed out after {}s", timeout.as_secs())),
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    /// A server-wide event never reaches one pane's stream, so `phux on`
    /// refuses it at once instead of waiting forever.
    #[test]
    fn a_server_wide_event_is_a_usage_error() {
        for event in SERVER_EVENT_NAMES {
            let args = OnArgs {
                event: (*event).to_owned(),
                target: Some("@1".to_owned()),
                command: vec!["/usr/bin/true".into()],
            };
            let code = run(&args, Some(PathBuf::from("/nonexistent/phux.sock")));
            assert_eq!(
                code,
                ExitCode::from(crate::exit_codes::EXIT_USAGE),
                "{event}"
            );
        }
        assert!(event_refusal("command_finished").is_none());
        assert!(event_refusal("no_such_event").is_some());
    }

    #[test]
    fn record_updates_are_waitable_but_never_dispatch_handlers() {
        for name in ["agent_state", "controller_changed", "ports_changed"] {
            assert!(super::super::gate_refusal(&[name.to_owned()], false).is_none());
            assert!(super::super::watch_event_names().contains(&name));
            assert!(event_refusal(name).is_some(), "{name}");
        }
    }

    #[tokio::test]
    async fn an_executable_text_file_without_a_shebang_is_not_run_in_a_shell() {
        let dir = tempfile::tempdir().unwrap();
        let handler = dir.path().join("text-file");
        std::fs::write(&handler, "exit 0\n").unwrap();
        std::fs::set_permissions(&handler, std::fs::Permissions::from_mode(0o700)).unwrap();
        let result = handle(
            &[handler.into_os_string()],
            "{}".into(),
            Duration::from_secs(2),
        )
        .await;
        assert!(result.is_err(), "{result:?}");
    }

    #[tokio::test]
    async fn an_expired_handler_is_a_visible_failure() {
        let result = handle(
            &["/bin/sleep".into(), "30".into()],
            "{}".into(),
            Duration::from_millis(100),
        )
        .await;
        assert!(result.unwrap_err().contains("handler timed out"));
    }
}
