//! Real wire decoding and kernel import for publication acceptance fixtures.

use super::*;
use phux_client_core::engine::{CanonicalGeometry, ghostty::GhosttyAdapter};
use phux_client_core::session::{EffectBuffer, KernelInput, SessionKernel};
use phux_terminal::actor::{NativeHistoryRequest, TerminalHandle};

pub(super) struct Replica {
    pub(super) kernel: SessionKernel<GhosttyAdapter>,
    pub(super) frames: Vec<FrameKind>,
    effects: EffectBuffer,
}

impl Replica {
    pub(super) fn output_sequences(&self) -> Vec<u64> {
        self.frames
            .iter()
            .filter_map(|frame| match frame {
                FrameKind::ResourceOutput { seq, .. } => Some(*seq),
                _ => None,
            })
            .collect()
    }

    pub(super) fn new() -> Self {
        Self {
            kernel: SessionKernel::new(
                GhosttyAdapter::new(BootstrapLimits::default()),
                native_profile(),
            ),
            frames: Vec::new(),
            effects: EffectBuffer::new(),
        }
    }

    pub(super) fn import(&mut self, frame: &FrameKind) {
        let mut encoded = bytes::BytesMut::new();
        frame.encode(&mut encoded);
        let (frame, tail) = FrameKind::decode(&encoded).expect("wire decode");
        assert!(tail.is_empty());
        let input = input(&frame);
        if let Some(input) = input {
            self.kernel
                .update(input, &mut self.effects)
                .expect("real kernel import");
        }
        self.frames.push(frame);
    }

    pub(super) fn drain(&mut self, mailbox: &mut tokio::sync::mpsc::Receiver<Outbound>) {
        while let Ok(outbound) = mailbox.try_recv() {
            let Outbound::Frame(frame) = outbound else {
                panic!("wire frame")
            };
            self.import(&frame);
        }
    }

    pub(super) async fn through_ready(
        &mut self,
        mailbox: &mut tokio::sync::mpsc::Receiver<Outbound>,
        generation: BootstrapId,
    ) {
        self.through(mailbox, "pump READY deadline", |frame| {
            matches!(frame, FrameKind::BootstrapReady { bootstrap_id, .. } if *bootstrap_id == generation)
        }).await;
    }

    pub(super) async fn through_output(
        &mut self,
        mailbox: &mut tokio::sync::mpsc::Receiver<Outbound>,
        sequence: u64,
    ) {
        self.through(
            mailbox,
            "live output deadline",
            |frame| matches!(frame, FrameKind::ResourceOutput { seq, .. } if *seq == sequence),
        )
        .await;
    }

    async fn through(
        &mut self,
        mailbox: &mut tokio::sync::mpsc::Receiver<Outbound>,
        deadline: &str,
        reached: impl Fn(&FrameKind) -> bool,
    ) {
        loop {
            let outbound = tokio::time::timeout(std::time::Duration::from_secs(10), mailbox.recv())
                .await
                .expect(deadline)
                .expect("pump alive");
            let Outbound::Frame(frame) = outbound else {
                panic!("wire frame")
            };
            let done = reached(&frame);
            self.import(&frame);
            if done {
                return;
            }
        }
    }

    pub(super) async fn finish_history(&mut self, terminal: &TerminalHandle, owner: u64) -> usize {
        use phux_client_core::session::{KernelEffect, KernelSend};
        let (outbound, _receiver) = tokio::sync::mpsc::channel(1);
        let mut pages = 0;
        loop {
            let request = self
                .effects
                .as_slice()
                .iter()
                .rev()
                .find_map(|effect| match effect {
                    KernelEffect::Send(KernelSend::HistoryRequest {
                        key,
                        cursor,
                        max_bytes,
                        max_rows,
                    }) => Some((
                        key.terminal_id.clone(),
                        key.stream_id,
                        key.bootstrap_id,
                        cursor.clone(),
                        *max_bytes,
                        *max_rows,
                    )),
                    _ => None,
                });
            self.effects.clear();
            let Some((terminal_id, stream_id, bootstrap_id, cursor, max_bytes, max_rows)) = request
            else {
                break;
            };
            let (reply, response) = oneshot::channel();
            terminal
                .native_history
                .send(NativeHistoryRequest {
                    permit: outbound.clone().reserve_owned().await.expect("permit"),
                    owner,
                    terminal_id,
                    stream_id,
                    bootstrap_id,
                    cursor: cursor.into(),
                    max_bytes,
                    max_rows,
                    limits: BootstrapLimits::default(),
                    reply,
                })
                .await
                .expect("real history request");
            let frame = response
                .await
                .expect("history reply")
                .result
                .expect("history result");
            assert!(matches!(frame, FrameKind::HistoryPage { .. }));
            self.import(&frame);
            pages += 1;
            assert!(pages < 1024, "bounded progressive history");
        }
        assert_eq!(
            self.kernel
                .history_cache(&phux_protocol::ids::ResourceId::local(1))
                .expect("history cache")
                .status()
                .state,
            phux_client_core::history::HistoryLoadState::Complete
        );
        pages
    }
}

fn input(frame: &FrameKind) -> Option<KernelInput<'_>> {
    // Publication permits a narrower set than the general stream decoder.
    match frame {
        FrameKind::ResourceSpawned { .. } => return None,
        FrameKind::BootstrapBegin { cols, rows, .. } => {
            assert!(CanonicalGeometry::new(*cols, *rows).is_some(), "geometry");
        }
        FrameKind::BootstrapChunk { .. }
        | FrameKind::BootstrapReady { .. }
        | FrameKind::BootstrapTombstone { .. }
        | FrameKind::HistoryPage { .. }
        | FrameKind::ResourceOutput { .. } => {}
        other => panic!("unexpected publication frame: {other:?}"),
    }
    Some(KernelInput::from_stream_frame(frame).expect("publication stream input"))
}
