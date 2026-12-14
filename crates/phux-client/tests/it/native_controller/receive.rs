use super::*;
use phux_client::attach::connection::install_deadline;

#[tokio::test]
async fn held_receive_does_not_block_publish_complete_or_close() {
    let fixture = Fixture::start(0);
    let controller = Arc::new(fixture.controller().await);
    let receiver = {
        let controller = Arc::clone(&controller);
        tokio::spawn(async move { controller.receive().await })
    };
    timeout(DEADLINE, fixture.broker.receive_started.notified())
        .await
        .unwrap();
    let receipt = timeout(DEADLINE, controller.publish(notice("draining SDK output")))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(receipt.publication_id, 1);
    let result = NativeCommandResult {
        operation_id: 91,
        disposition: NativeDisposition::Queued,
        detail: Some("UI sent only".into()),
    };
    timeout(DEADLINE, controller.complete(result.clone()))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        fixture.broker.completions.lock().await.as_slice(),
        &[result]
    );
    fixture.broker.release_receive.notify_one();
    let command = timeout(DEADLINE, receiver).await.unwrap().unwrap().unwrap();
    assert_eq!(command.operation_id, 91);
    let receiver = {
        let controller = Arc::clone(&controller);
        tokio::spawn(async move { controller.receive().await })
    };
    timeout(DEADLINE, fixture.broker.receive_started.notified())
        .await
        .unwrap();
    timeout(DEADLINE, controller.close())
        .await
        .unwrap()
        .unwrap();
    drop(controller);
    assert!(matches!(
        timeout(DEADLINE, receiver).await.unwrap().unwrap(),
        Err(ClientError::Closed { .. })
    ));
}

/// The CLI installs a process-wide 10s bound; library tests normally do not.
/// Run this case alone in a child so no parallel test inherits its deadline.
#[test]
fn native_receive_outlives_cli_reply_deadline() {
    const CHILD: &str = "NATIVE_RECEIVE_DEADLINE_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "native_controller::receive::native_receive_outlives_cli_reply_deadline",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success(),
            "isolated native receive regression failed:\n{stdout}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            stdout.contains("1 passed; 0 failed"),
            "isolated regression must actually run, not match zero tests: {stdout}"
        );
        return;
    }
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            timeout(Duration::from_secs(30), async {
                idle_receive_with_cli_deadline().await;
                initial_registration_hello_stays_bounded().await;
                receive_hello_stays_bounded().await;
            })
            .await
            .unwrap();
        });
}

async fn idle_receive_with_cli_deadline() {
    install_deadline(Some(Duration::from_secs(10)));
    let fixture = Fixture::start(0);
    let controller = Arc::new(fixture.controller().await);
    let receiver = {
        let controller = Arc::clone(&controller);
        tokio::spawn(async move { controller.receive().await })
    };
    timeout(DEADLINE, fixture.broker.receive_started.notified())
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_secs(11)).await;
    assert_eq!(
        fixture.broker.generation.load(Ordering::Acquire),
        1,
        "an idle Receive must not time out and re-register its controller"
    );
    assert!(!receiver.is_finished());
    let receipt = timeout(
        DEADLINE,
        controller.publish(notice("still the original binding")),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(receipt.publication_id, 1);
    fixture.broker.release_receive.notify_one();
    let command = timeout(DEADLINE, receiver).await.unwrap().unwrap().unwrap();
    assert_eq!(command.operation_id, 91);
    assert_eq!(fixture.broker.generation.load(Ordering::Acquire), 1);
    controller.close().await.unwrap();
}

async fn initial_registration_hello_stays_bounded() {
    // Only the receive reply is unbounded: a silent HELLO still times out.
    install_deadline(Some(Duration::from_millis(100)));
    let directory = tempfile::tempdir().unwrap();
    let socket = directory.path().join("silent-hello.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        assert!(matches!(
            read_frame(&mut stream).await,
            Some(FrameKind::Hello { .. })
        ));
        std::future::pending::<()>().await;
        drop(stream);
    });
    let result = timeout(
        DEADLINE,
        NativeController::connect(&socket, ResourceId::local(22), "a".into(), "proof".into()),
    )
    .await
    .unwrap();
    assert!(matches!(
        result,
        Err(ClientError::Transport(phux_client::attach::outcome::AttachError::Io(error)))
            if error.kind() == std::io::ErrorKind::TimedOut
    ));
    server.abort();
    assert!(server.await.unwrap_err().is_cancelled());
}

async fn receive_hello_stays_bounded() {
    // The changed boundary is the later receive socket's HELLO, not just
    // the initial registration above. Make only subsequent handshakes stall.
    install_deadline(None);
    let fixture = Fixture::start(0);
    let controller = fixture.controller().await;
    install_deadline(Some(Duration::from_millis(100)));
    fixture.broker.hold_hello.store(true, Ordering::Release);
    let result = timeout(DEADLINE, controller.receive()).await.unwrap();
    assert!(matches!(
        result,
        Err(ClientError::Transport(phux_client::attach::outcome::AttachError::Io(error)))
            if error.kind() == std::io::ErrorKind::TimedOut
    ));
    assert_eq!(fixture.broker.generation.load(Ordering::Acquire), 1);
}
