//! Wire-level host consumer regressions, with no provider process or production socket.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use bytes::BytesMut;
use phux_client::native_agent::NativeController;
use phux_protocol::caps::{
    BootstrapCapabilities, ServerCapabilities, ServerFeatureExt, ServerFeatureExtSet,
    select_bootstrap_profile,
};
use phux_protocol::native_agent::{
    NativeCommand, NativeCommandResult, NativeIntent, NativePublicationReceipt, NativeRequest,
    NativeUpdate,
};
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue, ErrorCode, FrameKind};
use phux_protocol::{PROTOCOL_VERSION, ResourceId};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{Mutex, Notify};
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::timeout;

const DEADLINE: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Broker {
    generation: AtomicU64,
    advertises_native: AtomicBool,
    hold_hello: AtomicBool,
    lose_acks: AtomicUsize,
    publishes: Mutex<Vec<(u64, u64, NativeUpdate)>>,
    accepted: Mutex<HashMap<u64, (NativeUpdate, NativePublicationReceipt)>>,
    completions: Mutex<Vec<NativeCommandResult>>,
    receive_started: Notify,
    release_receive: Notify,
    fenced: Notify,
    fence_sent: Notify,
    delay_registration_for_fence: AtomicBool,
    refuse_publish: Mutex<Option<ErrorCode>>,
    refuse_complete: Mutex<Option<ErrorCode>>,
    refuse_close: Mutex<Option<ErrorCode>>,
    closes: AtomicUsize,
}

struct Fixture {
    dir: tempfile::TempDir,
    task: JoinHandle<()>,
    broker: Arc<Broker>,
}

impl Fixture {
    fn start(lost_acks: usize) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let listener = UnixListener::bind(dir.path().join("native.sock")).unwrap();
        let broker = Arc::new(Broker::default());
        broker.advertises_native.store(true, Ordering::Release);
        broker.lose_acks.store(lost_acks, Ordering::Release);
        let owned = Arc::clone(&broker);
        let task = tokio::spawn(async move {
            let mut clients = JoinSet::new();
            loop {
                tokio::select! {
                    result = listener.accept() => {
                        let (stream, _) = result.unwrap();
                        let broker = Arc::clone(&owned);
                        clients.spawn(async move { serve(stream, broker).await; });
                    }
                    _ = clients.join_next(), if !clients.is_empty() => {}
                }
            }
        });
        Self { dir, task, broker }
    }

    async fn controller(&self) -> NativeController {
        NativeController::connect(
            self.dir.path().join("native.sock"),
            ResourceId::local(22),
            "activation-A".into(),
            "private-binding".into(),
        )
        .await
        .unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn read_frame(stream: &mut UnixStream) -> Option<FrameKind> {
    let mut length = [0_u8; 4];
    stream.read_exact(&mut length).await.ok()?;
    let body = u32::from_be_bytes(length) as usize;
    let mut bytes = vec![0_u8; body + 4];
    bytes[..4].copy_from_slice(&length);
    stream.read_exact(&mut bytes[4..]).await.ok()?;
    let (frame, rest) = FrameKind::decode(&bytes).unwrap();
    assert!(rest.is_empty());
    Some(frame)
}

async fn send(stream: &mut UnixStream, frame: FrameKind) {
    let mut bytes = BytesMut::new();
    frame.encode(&mut bytes);
    let _ = stream.write_all(&bytes).await;
}

fn json<T: serde::Serialize>(value: &T) -> CommandResult {
    CommandResult::OkWith(CommandValue::Json(serde_json::to_string(value).unwrap()))
}

enum PeerResponse {
    Reply(CommandResult),
    Fenced,
    LostAck,
}

mod handshake;
mod receive;
use handshake::handshake;

async fn register_response(broker: &Broker) -> CommandResult {
    let generation = broker.generation.fetch_add(1, Ordering::AcqRel) + 1;
    broker.fenced.notify_waiters();
    if generation > 1 && broker.delay_registration_for_fence.load(Ordering::Acquire) {
        // Deliver the old receive's refusal before Register's JSON,
        // forcing the client's cross-connection generation race.
        broker.fence_sent.notified().await;
    }
    json(&serde_json::json!({"generation": generation}))
}

async fn receive_response(broker: &Broker, activation: String, generation: u64) -> PeerResponse {
    assert_eq!(generation, broker.generation.load(Ordering::Acquire));
    broker.receive_started.notify_one();
    tokio::select! {
        () = broker.release_receive.notified() => PeerResponse::Reply(json(&NativeCommand {
            operation_id: 91,
            activation,
            intent: NativeIntent::Prompt {
                text: "one actual prompt".into(),
            },
        })),
        () = broker.fenced.notified() => PeerResponse::Fenced,
    }
}

async fn publication_response(
    broker: &Broker,
    generation: u64,
    publication_id: u64,
    update: NativeUpdate,
) -> PeerResponse {
    assert_eq!(generation, broker.generation.load(Ordering::Acquire));
    broker
        .publishes
        .lock()
        .await
        .push((generation, publication_id, update.clone()));
    let refusal = *broker.refuse_publish.lock().await;
    if let Some(code) = refusal {
        return PeerResponse::Reply(CommandResult::Error {
            code,
            message: "native source unavailable".into(),
        });
    }
    let receipt = {
        let mut accepted = broker.accepted.lock().await;
        let seq = accepted.len() as u64 + 1;
        let (original, receipt) = accepted.entry(publication_id).or_insert_with(|| {
            (
                update.clone(),
                NativePublicationReceipt {
                    publication_id,
                    first_seq: seq,
                    last_seq: seq,
                },
            )
        });
        assert_eq!(
            &update, original,
            "changed payload must not reuse an identity"
        );
        let receipt = receipt.clone();
        drop(accepted);
        receipt
    };
    if broker
        .lose_acks
        .try_update(Ordering::AcqRel, Ordering::Acquire, |remaining| {
            remaining.checked_sub(1)
        })
        .is_ok()
    {
        return PeerResponse::LostAck; // Acceptance happened; only its acknowledgement was lost.
    }
    PeerResponse::Reply(json(&receipt))
}

async fn completion_response(
    broker: &Broker,
    generation: u64,
    result: NativeCommandResult,
) -> CommandResult {
    assert_eq!(generation, broker.generation.load(Ordering::Acquire));
    broker.completions.lock().await.push(result);
    let refusal = *broker.refuse_complete.lock().await;
    refusal.map_or(CommandResult::Ok, |code| CommandResult::Error {
        code,
        message: "server upgrading; retry completion".into(),
    })
}

async fn close_response(broker: &Broker, generation: u64) -> CommandResult {
    assert_eq!(generation, broker.generation.load(Ordering::Acquire));
    broker.closes.fetch_add(1, Ordering::AcqRel);
    let refusal = *broker.refuse_close.lock().await;
    refusal.map_or(CommandResult::Ok, |code| CommandResult::Error {
        code,
        message: "server upgrading; retry close".into(),
    })
}

async fn serve(mut stream: UnixStream, broker: Arc<Broker>) {
    handshake(&mut stream, &broker).await;
    while let Some(frame) = read_frame(&mut stream).await {
        let FrameKind::Command {
            request_id,
            command: Command::NativeAgent { request },
        } = frame
        else {
            panic!("controller must use only dedicated native requests");
        };
        let response = match request.into_request() {
            NativeRequest::Register {
                agent_session_id,
                activation,
                binding_proof,
            } => {
                assert_binding(&agent_session_id, &activation, &binding_proof);
                PeerResponse::Reply(register_response(&broker).await)
            }
            NativeRequest::Receive {
                agent_session_id,
                activation,
                binding_proof,
                generation,
            } => {
                assert_binding(&agent_session_id, &activation, &binding_proof);
                receive_response(&broker, activation, generation).await
            }
            NativeRequest::Publish {
                agent_session_id,
                activation,
                binding_proof,
                generation,
                publication_id,
                update,
            } => {
                assert_binding(&agent_session_id, &activation, &binding_proof);
                publication_response(&broker, generation, publication_id, update).await
            }
            NativeRequest::Complete {
                agent_session_id,
                activation,
                binding_proof,
                generation,
                result,
            } => {
                assert_binding(&agent_session_id, &activation, &binding_proof);
                PeerResponse::Reply(completion_response(&broker, generation, result).await)
            }
            NativeRequest::Close {
                agent_session_id,
                activation,
                binding_proof,
                generation,
            } => {
                assert_binding(&agent_session_id, &activation, &binding_proof);
                PeerResponse::Reply(close_response(&broker, generation).await)
            }
            request => panic!("host must never create a resource or replay input: {request:?}"),
        };
        let result = match response {
            PeerResponse::Reply(result) => result,
            PeerResponse::Fenced => {
                send(
                    &mut stream,
                    phux_wire_fixtures::command_err(
                        request_id,
                        ErrorCode::PreconditionFailed,
                        "native controller generation is fenced",
                    ),
                )
                .await;
                broker.fence_sent.notify_one();
                continue;
            }
            PeerResponse::LostAck => return,
        };
        send(&mut stream, FrameKind::CommandResult { request_id, result }).await;
    }
}

fn assert_binding(agent: &ResourceId, activation: &str, proof: &str) {
    assert_eq!(agent, &ResourceId::local(22));
    assert_eq!(activation, "activation-A");
    assert_eq!(proof, "private-binding");
}

fn notice(text: &str) -> NativeUpdate {
    NativeUpdate::Notice {
        level: "info".into(),
        text: text.into(),
    }
}

#[tokio::test]
async fn lost_publication_ack_reuses_payload_id_and_original_stamped_sequences() {
    let fixture = Fixture::start(1);
    let controller = fixture.controller().await;
    let update = notice("one transcript projection");
    let receipt = timeout(DEADLINE, controller.publish(update.clone()))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        receipt,
        NativePublicationReceipt {
            publication_id: 1,
            first_seq: 1,
            last_seq: 1
        }
    );
    assert_eq!(fixture.broker.generation.load(Ordering::Acquire), 2);
    assert_eq!(
        fixture.broker.publishes.lock().await.as_slice(),
        &[(1, 1, update.clone()), (2, 1, update)]
    );
    let next = controller.publish(notice("next output")).await.unwrap();
    drop(controller);
    assert_eq!(
        next,
        NativePublicationReceipt {
            publication_id: 2,
            first_seq: 2,
            last_seq: 2
        }
    );
    assert_eq!(fixture.broker.accepted.lock().await.len(), 2);
}
