//! Correlated requests: send one request frame, then read until the peer
//! answers its `request_id`, keeping every other frame for the caller.

use bytes::BytesMut;
use phux_protocol::caps::ServerFeatureExt;
use phux_protocol::wire::frame::{Command, CommandResult, FrameKind, Scope, SpawnResult};

use super::reply::refusal_for;
use super::{Answer, Reply, Session, SessionError};
use crate::control::forward::request_in;

/// One metadata value: the bytes, or `None` for an unset key.
type MetadataValue = Option<Vec<u8>>;

impl Session {
    /// Send one `COMMAND` and wait for its reply, keeping every frame the
    /// server interleaved ahead of it (see the interleave contract on
    /// [`super`]).
    ///
    /// The reply is a `COMMAND_RESULT` for `request_id`, or an `ERROR`
    /// correlated to it (docs/protocol.md), folded into [`CommandResult::Error`];
    /// without that a peer refusing an unimplemented command would hang the
    /// caller. An uncorrelated `ERROR` (a hub's satellite degradation
    /// notice) is not an answer and lands in [`Reply::interleaved`].
    ///
    /// # Errors
    ///
    /// Transport and decode failures; a server that closes without replying
    /// is [`SessionError::Disconnected`]. A native SDK command without
    /// negotiated `NATIVE_AGENT` support is refused before writing any bytes.
    pub async fn request(
        &mut self,
        request_id: u32,
        command: Command,
    ) -> Result<Reply, SessionError> {
        let archived = matches!(&command, Command::ResourceRelaunch { .. })
            || matches!(&command, Command::NativeAgent { request } if match request.request() {
                phux_protocol::native_agent::NativeRequest::Spawn { spec } =>
                    spec.guardian.is_some() || spec.guardian_key.is_some(),
                phux_protocol::native_agent::NativeRequest::PrepareRelaunch { .. }
                | phux_protocol::native_agent::NativeRequest::ApproveRelaunch { .. } => true,
                _ => false,
            });
        if archived
            && !self.negotiated_bootstrap().is_some_and(|negotiated| {
                negotiated
                    .server_features_ext2
                    .contains(phux_protocol::caps::ServerFeatureExt2::ArchivedLaunchAdmission)
            })
        {
            return Ok(Reply::new(
                CommandResult::error(
                    phux_protocol::wire::frame::ErrorCode::Unsupported,
                    "executing peer cannot prove archived launch admission; no archived execution was sent",
                ),
                Vec::new(),
            ));
        }
        if matches!(&command, Command::NativeAgent { .. })
            && !self.negotiated_bootstrap().is_some_and(|negotiated| {
                negotiated
                    .server_features_ext
                    .contains(ServerFeatureExt::NativeAgent)
            })
        {
            return Err(SessionError::Protocol(
                "Native SDK sessions require NATIVE_AGENT support; upgrade the executing host."
                    .into(),
            ));
        }
        let frame = FrameKind::Command {
            request_id,
            command,
        };
        let (answer, interleaved) = self
            .round_trip(request_id, &frame, |frame| match frame {
                FrameKind::CommandResult { request_id, result } => {
                    Some((*request_id, result.clone()))
                }
                _ => None,
            })
            .await?
            .into_parts();
        // `CommandResult::Error` carries exactly the `ERROR` payload.
        let result = answer.unwrap_or_else(|refusal| CommandResult::Error {
            code: refusal.code,
            message: refusal.message,
        });
        Ok(Reply::new(result, interleaved))
    }

    /// Send one `GET_METADATA` and wait for its `METADATA_VALUE`, keeping
    /// interleaved frames. A refusal is an `Err` answer, distinct from an
    /// unset key (`Ok(None)`).
    ///
    /// # Errors
    ///
    /// Transport and decode failures.
    pub async fn request_metadata(
        &mut self,
        request_id: u32,
        scope: Scope,
        key: String,
    ) -> Result<Reply<Answer<MetadataValue>>, SessionError> {
        let frame = FrameKind::GetMetadata {
            request_id,
            scope,
            key,
        };
        self.round_trip(request_id, &frame, |frame| match frame {
            FrameKind::MetadataValue { request_id, value } => Some((*request_id, value.clone())),
            _ => None,
        })
        .await
    }

    /// Send one `SPAWN_RESOURCE` and wait for its `RESOURCE_SPAWNED`,
    /// keeping interleaved frames. The correlation id is read from `frame`.
    /// A satellite may answer a relayed spawn with a correlated `ERROR`,
    /// which becomes an `Err` answer.
    ///
    /// # Errors
    ///
    /// [`SessionError::Protocol`] when `frame` is not a `SPAWN_RESOURCE`;
    /// otherwise transport and decode failures.
    pub async fn request_spawn(
        &mut self,
        frame: &FrameKind,
    ) -> Result<Reply<Answer<SpawnResult>>, SessionError> {
        let FrameKind::SpawnResource { request_id, .. } = frame else {
            return Err(SessionError::Protocol(format!(
                "request_spawn needs a SPAWN_RESOURCE frame, got {frame:?}",
            )));
        };
        self.round_trip(*request_id, frame, |frame| match frame {
            FrameKind::ResourceSpawned { request_id, result } => {
                Some((*request_id, result.clone()))
            }
            _ => None,
        })
        .await
    }

    /// Send `frame`, then read until the peer answers `request_id`.
    ///
    /// The one correlation loop: `recognize` names one pair's reply frame;
    /// the correlated-`ERROR` arm lives here so no pair can forget it. It
    /// borrows each frame and clones the payload out, so an unrecognized
    /// frame is kept whole.
    async fn round_trip<T>(
        &mut self,
        request_id: u32,
        frame: &FrameKind,
        recognize: impl Fn(&FrameKind) -> Option<(u32, T)>,
    ) -> Result<Reply<Answer<T>>, SessionError> {
        self.send(frame).await?;
        let mut interleaved = Vec::new();
        // A pane waits on an ssh-agent request, which no caller of a request
        // answers: it stays queued for the next `recv`.
        let mut agent_requests = Vec::new();
        loop {
            let frame = self.recv().await?;
            if let Some(answer) = answer_to(&frame, request_id, &recognize) {
                for bytes in agent_requests.into_iter().rev() {
                    self.inbound.push_front(bytes);
                }
                return Ok(Reply::new(answer, interleaved));
            }
            if request_in(&frame).is_some() {
                let mut bytes = BytesMut::new();
                frame.encode(&mut bytes);
                agent_requests.push(bytes.freeze());
            } else {
                interleaved.push(frame);
            }
        }
    }
}

/// `frame`'s answer to `request_id`, if it is one: the recognized reply, or
/// a correlated refusal.
fn answer_to<T>(
    frame: &FrameKind,
    request_id: u32,
    recognize: impl Fn(&FrameKind) -> Option<(u32, T)>,
) -> Option<Answer<T>> {
    if let Some((got, value)) = recognize(frame)
        && got == request_id
    {
        return Some(Ok(value));
    }
    refusal_for(frame, request_id).map(Err)
}
