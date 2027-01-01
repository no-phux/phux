//! Files of the machine, a piece at a time.

use phux_protocol::v2 as wire;
use phux_protocol::v2::host::{
    FILE, FileAsked, JSON, PUT, PUT_PIECE, Put, REPLY, put_bytes, read_piece, read_reply,
};
use phux_protocol::v2::server::{Failed, Failure};
use phux_protocol::wire::frame::{
    CommandResult, CommandValue, FileChunk, FileUploadAck, FrameKind, TYPE_COMMAND_RESULT,
};

use crate::blocks::link::{Link, LinkError};

impl Link {
    /// One piece of a file on that machine.
    ///
    /// # Errors
    ///
    /// [`LinkError`].
    pub async fn read_file(&mut self, asked: &FileAsked) -> Result<FileChunk, LinkError> {
        let args = serde_json::json!(asked).to_string();
        let args = wire::Opaque::new(JSON, args);
        let answer = self.read_from(wire::Target::Host, FILE, args).await?;
        read_piece(&answer.bytes).map_err(LinkError::Nonsense)
    }

    /// One piece of a file for the machine. The answer names the next offset,
    /// and the path once the last piece's digest matches.
    ///
    /// # Errors
    ///
    /// [`LinkError`]. A refusal is what 1.x says.
    pub async fn put_file(&mut self, put: &Put) -> Result<FileUploadAck, LinkError> {
        let args = wire::Opaque::new(PUT_PIECE, put_bytes(put));
        let answer = self.call(wire::Target::Host, PUT, args, false).await?;
        upload_ack(&answer)
    }
}

/// What an answer to `PUT` says.
pub(super) fn upload_ack(answer: &wire::Opaque) -> Result<FileUploadAck, LinkError> {
    if answer.format.as_str() != REPLY {
        return Err(LinkError::Nonsense(format!("{PUT} answers in {REPLY}")));
    }
    let message = read_reply(TYPE_COMMAND_RESULT, &answer.bytes).map_err(LinkError::Nonsense)?;
    let FrameKind::CommandResult { result, .. } = message else {
        return Err(LinkError::Nonsense(
            "that is not an upload answer".to_owned(),
        ));
    };
    match result {
        CommandResult::OkWith(CommandValue::FileUpload(ack)) => Ok(ack),
        CommandResult::Error { code, message } => Err(LinkError::Refused(Box::new(Failed {
            request_id: None,
            code,
            message,
            refusal: None,
            outcome: Some(Failure::Refused),
            operation: None,
        }))),
        _ => Err(LinkError::Nonsense(
            "that is not an upload answer".to_owned(),
        )),
    }
}
