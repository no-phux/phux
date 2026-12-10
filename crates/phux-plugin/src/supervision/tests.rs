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

/// The exchange watches the same cancellation, so it can see one that landed
/// after the supervisor last looked. Cancelling and failing in one poll is
/// that moment, every time.
#[tokio::test]
async fn an_exchange_that_fails_on_cancellation_is_cancelled() {
    let (owner, cancel) = watch::channel(false);
    let (retire, _retired) = watch::channel(false);
    let mut command = Command::new("/bin/sh");
    command.args(["-c", "sleep 30"]);
    let output = supervise::<(), _, _>(
        command,
        Some(Duration::from_secs(5)),
        true,
        Signals { cancel, retire },
        move |_pipes, _group| async move {
            owner.send(true).map_err(|error| error.to_string())?;
            Err("invocation retired with an effect pending".to_owned())
        },
    )
    .await;
    assert_eq!(output.outcome, SessionOutcome::Cancelled);
}
