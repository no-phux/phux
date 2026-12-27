//! Headless executions own a child, with no terminal or projection actor.

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn executable_text_without_an_interpreter_is_refused() -> std::io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir()?;
        let program = dir.path().join("plain-text");
        std::fs::write(&program, b"exit 0\n")?;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700))?;
        assert!(
            spawn(&ProcessLaunch {
                argv: vec![program.display().to_string()],
                cwd: Some(dir.path().to_owned()),
                env: Vec::new(),
            })
            .is_err()
        );
        Ok(())
    }

    #[tokio::test]
    async fn only_explicit_environment_reaches_the_child() -> Result<(), String> {
        for (env, code) in [(Vec::new(), 1), (vec![("HOME".into(), "/".into())], 0)] {
            let child = spawn(&ProcessLaunch {
                argv: vec!["/usr/bin/printenv".into(), "HOME".into()],
                cwd: Some("/".into()),
                env,
            })?;
            let outcome = reap(child, &ExecutionStop::default()).await;
            assert_eq!(outcome, ExitOutcome::exited(code));
        }
        Ok(())
    }

    #[tokio::test]
    async fn shutdown_reaps_the_isolated_child() -> Result<(), Box<dyn std::error::Error>> {
        let child = spawn(&ProcessLaunch {
            argv: vec!["/bin/sleep".into(), "30".into()],
            cwd: Some("/".into()),
            env: Vec::new(),
        })?;
        let pid = nix::unistd::Pid::from_raw(i32::try_from(child.id().ok_or("missing pid")?)?);
        assert_eq!(nix::unistd::getsid(Some(pid))?, pid);
        assert_eq!(nix::unistd::getpgid(Some(pid))?, pid);
        let shutdown = ExecutionStop::default();
        shutdown.force.cancel();
        let outcome =
            tokio::time::timeout(std::time::Duration::from_secs(2), reap(child, &shutdown)).await?;
        assert_eq!(outcome, ExitOutcome::signaled(libc::SIGKILL));
        Ok(())
    }
}
