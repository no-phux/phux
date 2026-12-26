//! `phux upload` on a 2.0 server. The file is for the machine, so its target
//! only has to be there, whatever kind it is.

use bytes::Bytes;
use phux_client::blocks::LinkError;
use phux_client::upload::{UploadError, UploadOutcome, UploadReceipt, infer_extension, load_file};
use phux_protocol::ids::ResourceId;
use phux_protocol::v2::host::{MAX_PUT, Put};
use sha2::{Digest, Sha256};
use tokio::time::{Instant, timeout_at};

use super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Two, codes, connect};
use crate::commands::UploadArgs;
use crate::commands::upload::{print_receipt, source_error};

pub(super) async fn run(mut two: Two, args: UploadArgs) -> Done {
    let deadline = Instant::now() + args.timeout.get();
    if let Some(message) = source_error(&args.file, args.extension.as_deref()) {
        return Err(not_begun(message, EXIT_USAGE));
    }
    let target = two.block(&args.target).await?;
    let extension = args.extension;
    let extension = extension.unwrap_or_else(|| infer_extension(&args.file));
    let data = timeout_at(deadline, load_file(args.file)).await;
    let data = data.unwrap_or(Err(UploadError::Deadline));
    let data: Bytes = data
        .map_err(|why| not_begun(&why.to_string(), EXIT_FAILURE))?
        .into();
    let sha256 = Sha256::digest(&data).into();
    let upload = Upload {
        id: *uuid::Uuid::new_v4().as_bytes(),
        extension,
        sha256,
        data,
    };
    let sent = timeout_at(deadline, upload.send(&mut two)).await;
    let sent = sent.unwrap_or_else(|_| Err(LinkError::Nonsense("it took too long".to_owned())));
    let (outcome, path, code, message) = match sent {
        Ok(path) => (UploadOutcome::Completed, Some(path), None, String::new()),
        Err(LinkError::Refused(no)) => {
            let code = Some(no.code.as_wire());
            (UploadOutcome::Refused, None, code, no.message)
        }
        // Part of it may be there, or all of it.
        Err(why) => (UploadOutcome::Unknown, None, None, why.to_string()),
    };
    let receipt = UploadReceipt {
        terminal_id: ResourceId::local(target.alias.0),
        transfer_id: 1,
        outcome,
        path,
        code,
        message,
    };
    Ok(print_receipt(&receipt, two.json))
}

fn not_begun(message: &str, status: u8) -> Refusal {
    Refusal::new(codes::TRANSPORT, message, "nothing was sent", status)
}

struct Upload {
    id: [u8; 16],
    extension: String,
    data: Bytes,
    sha256: [u8; 32],
}

impl Upload {
    /// Send all of it, and where it is there. A connection that breaks is made
    /// again once; the server knows the piece that it has already.
    async fn send(&self, two: &mut Two) -> Result<String, LinkError> {
        let mut at = 0;
        let mut is_new = false;
        loop {
            let ack = match two.link.put_file(&self.piece(at)).await {
                Err(why) if why.is_lost() && !is_new => {
                    is_new = true;
                    two.link = connect(&two.socket).await.map_err(|_| why)?;
                    continue;
                }
                ack => ack?,
            };
            let next = usize::try_from(ack.next_offset).unwrap_or(usize::MAX);
            match ack.path {
                Some(path) if next == self.data.len() => return Ok(path),
                None if (at + 1..self.data.len()).contains(&next) => at = next,
                _ => {
                    let why = "the server's answer does not fit what was sent";
                    return Err(LinkError::Nonsense(why.to_owned()));
                }
            }
        }
    }

    fn piece(&self, at: usize) -> Put {
        let end = self.data.len().min(at + MAX_PUT);
        Put {
            upload_id: self.id,
            offset: at as u64,
            extension: self.extension.clone(),
            data: self.data.slice(at..end),
            sha256: (end == self.data.len()).then_some(self.sha256),
        }
    }
}
