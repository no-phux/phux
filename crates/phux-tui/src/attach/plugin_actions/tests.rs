//! Failure toasts for completed plugin action jobs.

use super::*;

fn completed_run(command: &str, exit_code: i32, stdout: &str, stderr: String) -> PluginRunResult {
    PluginRunResult {
        plugin_id: "p".to_owned(),
        action_id: "a".to_owned(),
        result: Ok(phux_plugin::PluginActionOutput {
            schema_version: 1,
            plugin_id: "p".to_owned(),
            action_id: "a".to_owned(),
            command: vec![command.to_owned()],
            cwd: std::path::PathBuf::from("/"),
            outcome: phux_plugin::PluginActionOutcome::Completed,
            exit_code: Some(exit_code),
            stdout: stdout.to_owned(),
            stderr,
            duration_ms: 1,
        }),
    }
}

#[test]
fn failure_toast_is_none_on_success() {
    let result = completed_run("true", 0, "fine", String::new());
    assert!(run_succeeded(&result));
    assert!(failure_toast(&result).is_none());
}

#[test]
fn failure_toast_carries_exit_code_and_stderr_tail() {
    let result = completed_run("false", 2, "", "boom: file not found".to_owned());
    let Toast { title, lines } = failure_toast(&result).expect("failure produces a toast");
    assert_eq!(title, "Plugin action failed");
    assert_eq!(lines[0], "p a");
    assert!(lines.iter().any(|l| l.contains("exit code 2")));
    assert!(lines.iter().any(|l| l.contains("boom: file not found")));
}

#[test]
fn failure_toast_elides_long_output_keeping_the_tail() {
    let mut stderr = String::new();
    for i in 0..100 {
        use std::fmt::Write as _;
        let _ = writeln!(stderr, "line {i}");
    }
    let result = completed_run("x", 1, "", stderr);
    let lines = failure_toast(&result).expect("toast").lines;
    assert!(lines.len() <= TOAST_MAX_LINES + 1, "got {}", lines.len());
    assert!(
        lines.iter().any(|l| l.contains("line 99")),
        "tail line kept: {lines:?}"
    );
    assert!(lines.iter().any(|l| l.contains("elided")));
}

#[test]
fn failure_toast_reports_pre_exec_error() {
    let result = PluginRunResult {
        plugin_id: "p".to_owned(),
        action_id: "a".to_owned(),
        result: Err("plugin \"p\" is not configured".to_owned()),
    };
    let lines = failure_toast(&result).expect("toast").lines;
    assert!(lines[1].contains("not configured"));
}
