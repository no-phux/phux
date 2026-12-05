use super::*;
use phux_plugin::{CommandSpec, PluginActionOutcome, run_log::RunRecord};
use tokio_util::sync::CancellationToken;

#[test]
fn verbose_hooks_drain_both_streams_finish_work_and_keep_final_diagnostics() {
    crate::test_support::block_on_local(async {
        for code in [0, 7] {
            let tmp = tempfile::tempdir().unwrap();
            let script = format!(
                "i=0; while [ \"$i\" -lt 8192 ]; do printf '01234567890123456789012345678901'; printf 'abcdefghijklmnopqrstuvwxyz012345' >&2; i=$((i+1)); done; touch completed; printf 'stdout-final\\n'; printf 'actual-final-context-{code}\\n' >&2; exit {code}"
            );
            let argv = vec!["/bin/sh".into(), "-c".into(), script];
            let output = super::super::worker::run(
                CommandSpec {
                    argv: argv.clone(),
                    cwd: Some(tmp.path().into()),
                    env: vec![],
                    timeout: Some(Duration::from_secs(30)),
                },
                CancellationToken::new(),
            )
            .await
            .unwrap();
            assert!(tmp.path().join("completed").exists());
            assert_eq!(output.outcome, PluginActionOutcome::Completed);
            assert_eq!(output.exit_code, Some(code));
            assert!(output.stdout.len() <= super::super::output::LIMIT);
            assert!(output.stderr.len() <= super::super::output::LIMIT);
            assert!(output.stdout.ends_with("stdout-final\n"));
            assert!(
                output
                    .stderr
                    .ends_with(&format!("actual-final-context-{code}\n"))
            );
            let record = RunRecord::from_hook("verbose", None, &argv, &Ok(output));
            assert_eq!(record.succeeded(), code == 0);
            assert!(record.stdout.ends_with("stdout-final\n"));
            assert!(
                record
                    .stderr
                    .ends_with(&format!("actual-final-context-{code}\n"))
            );
            assert!(record.stderr.len() < phux_plugin::run_log::OUTPUT_LIMIT_BYTES + 100);
        }
    });
}
