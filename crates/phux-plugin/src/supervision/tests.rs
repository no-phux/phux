use super::*;

/// Hold the exchange until real child-exit observation retires it. This
/// exercises exit-first deterministically, without a scheduling sleep.
#[tokio::test]
async fn observed_zero_exit_does_not_mask_a_buffered_exchange_failure() {
    let (_cancel, cancel) = watch::channel(false);
    let (retire, mut retired) = watch::channel(false);
    let mut command = Command::new("/bin/sh");
    command.args(["-c", "exit 0"]);
    let output = supervise::<(), _, _>(
        command,
        Some(Duration::from_secs(2)),
        true,
        Signals { cancel, retire },
        move |pipes, _group| async move {
            drop(pipes);
            retired.changed().await.map_err(|error| error.to_string())?;
            Err("buffered exchange failure".to_owned())
        },
    )
    .await;
    assert_eq!(output.outcome, SessionOutcome::Failed);
    assert_eq!(output.exit_code, Some(0));
    assert_eq!(
        output.result.unwrap_err().to_string(),
        "buffered exchange failure"
    );
}
