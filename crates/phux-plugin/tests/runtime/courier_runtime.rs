use super::session_runtime::{fixture, request};
use phux_plugin::{
    InvocationReceipt, InvocationStore, SessionOutcome, start_action_session,
    start_action_session_blocking,
};
use std::time::Duration;

const FACTS: &str = "read hello; printf same-file > \"$PHUX_PLUGIN_INVOCATION/facts\"; printf '%s\\n' '{\"type\":\"complete\"}'; cat >/dev/null";

async fn resolve_after_worker(store: &InvocationStore, receipt: &InvocationReceipt) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        match store.resolve(receipt) {
            Ok(()) => return,
            Err(error) => assert_eq!(error.kind(), std::io::ErrorKind::WouldBlock, "{error}"),
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "owned worker pin must retire"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

#[tokio::test]
async fn action_exit_and_endpoint_drop_do_not_release_native_lease_or_change_absolute_file() {
    let (_directory, config) = fixture(FACTS);
    let mut session = start_action_session(&config, &request(), &[]).expect("start");
    let lease = session.invocation_lease();
    let pin = lease.clone();
    let path = session.invocation_path().to_owned();
    let output = session.finish().await.expect("worker");
    assert_eq!(output.outcome, SessionOutcome::Completed, "{output:?}");
    drop(session);
    assert_eq!(lease.path(), path);
    assert_eq!(
        std::fs::read_to_string(path.join("facts")).expect("same file"),
        "same-file"
    );
    drop(lease);
    assert!(path.exists());
    drop(pin);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while path.exists() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "all pins must release"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

#[tokio::test]
async fn unknown_native_retirement_survives_sync_worker_runtime_and_all_original_owners() {
    let (_directory, config) = fixture(FACTS);
    let mut session =
        start_action_session_blocking(&config, &request(), &[]).expect("sync host start");
    let lease = session.invocation_lease();
    let store = lease.store();
    let receipt = store
        .preserve(
            &lease,
            "host=sync;incarnation=old;operation=17;delivery=unknown",
        )
        .expect("preserve BEFORE native dispatch");
    let path = receipt.invocation_path();
    assert_eq!(
        session.finish().await.expect("worker").outcome,
        SessionOutcome::Completed
    );
    drop(session);
    drop(lease);
    let store = InvocationStore::open(&InvocationStore::default_path()).expect("fresh host store");
    let captured = store
        .entries()
        .expect("reachable inspection")
        .into_iter()
        .find(|entry| entry.id == receipt.id())
        .expect("own entry")
        .receipt
        .expect("own evidence");
    assert_eq!(captured, receipt);
    let recovered = store.reopen(&captured).expect("same absolute directory");
    assert_eq!(recovered.path(), path);
    assert_eq!(
        std::fs::read_to_string(path.join("facts")).expect("reader still valid"),
        "same-file"
    );
    assert_eq!(
        store
            .resolve(&captured)
            .expect_err("native pin still active")
            .kind(),
        std::io::ErrorKind::WouldBlock
    );
    drop(recovered);
    resolve_after_worker(&store, &captured).await;
    assert!(!path.exists());
}

#[tokio::test]
async fn cancellation_and_direct_endpoint_drop_leave_preserved_courier_recoverable() {
    let (_directory, config) = fixture(
        "read hello; printf ready > \"$PHUX_PLUGIN_INVOCATION/facts\"; printf '%s\\n' '{\"type\":\"request\",\"id\":1,\"effect\":{\"effect\":\"notify\",\"message\":\"ready\"}}'; read reply; sleep 30",
    );
    let mut session = start_action_session(
        &config,
        &request(),
        &[phux_plugin::wire::Capability::ClientNotify],
    )
    .expect("start");
    let lease = session.invocation_lease();
    let store = lease.store();
    let receipt = store
        .preserve(&lease, "native unknown pending operation")
        .expect("durable handoff");
    session.next_request().await.expect("started child");
    drop(session);
    drop(lease);
    let recovered = store
        .reopen(&receipt)
        .expect("cancel cannot free native reader");
    assert_eq!(
        std::fs::read_to_string(recovered.path().join("facts")).expect("same reader"),
        "ready"
    );
    drop(recovered);
    resolve_after_worker(&store, &receipt).await;
}
