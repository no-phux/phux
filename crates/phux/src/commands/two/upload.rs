//! `phux upload` on a 2.0 server. The file is for the machine, so its target
//! only has to be there, whatever kind it is.

use phux_client::blocks::{LinkError, Upload};
use phux_client::upload::{UploadError, UploadOutcome, UploadReceipt, infer_extension, load_file};
use phux_protocol::ids::ResourceId;
use tokio::time::{Instant, timeout_at};

use super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Two, codes, connect};
use crate::commands::UploadArgs;
use crate::commands::upload::{print_receipt, source_error};

pub(super) async fn run(mut two: Two, args: UploadArgs) -> Done {
    let deadline = Instant::now() + args.timeout.get();
    let target = two.block(&args.target).await?;
    let extension = args.extension;
    let extension = extension.unwrap_or_else(|| infer_extension(&args.file));
    let data = timeout_at(deadline, load_file(args.file)).await;
    let data = data.unwrap_or(Err(UploadError::Deadline));
    let data = data.map_err(|why| not_begun(&why.to_string(), EXIT_FAILURE))?;
    let upload = Upload::new(extension, data.into());
    let sent = timeout_at(deadline, send(upload, &mut two)).await;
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

/// Whether an upload can start with that file and extension.
pub(super) fn check(args: &UploadArgs) -> Result<(), Refusal> {
    source_error(&args.file, args.extension.as_deref())
        .map_or(Ok(()), |message| Err(not_begun(message, EXIT_USAGE)))
}

fn not_begun(message: &str, status: u8) -> Refusal {
    Refusal::new(codes::TRANSPORT, message, "nothing was sent", status)
}

/// Send all of it, and where it is there. A connection that breaks is made
/// again once.
async fn send(mut upload: Upload, two: &mut Two) -> Result<String, LinkError> {
    let mut is_new = false;
    loop {
        let ack = match two.link.put_file(&upload.piece()).await {
            Err(why) if why.is_lost() && !is_new => {
                is_new = true;
                two.link = connect(&two.socket).await.map_err(|_| why)?;
                continue;
            }
            ack => ack?,
        };
        if let Some(path) = upload.went(ack)? {
            return Ok(path);
        }
    }
}
