//! `phux cp` between 2.0 servers. The file is for the computer it goes to, so
//! nothing has to run there. One piece at a time is held here.

use phux_client::copy::CopyReceipt;
use phux_client::upload::infer_extension;
use phux_protocol::v2::host::{FileAsked, MAX_PUT, Put};
use tokio::time::timeout;

use super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Two, codes, connect};
use crate::commands::CpArgs;
use crate::commands::attach::far::{Ends, Far, Takes};
use crate::commands::cp::{parse_dest, parse_source, print_receipt};
use crate::commands::download::refusal_words;

pub(super) async fn run(mut two: Two, args: CpArgs) -> Done {
    let usage = |message| Refusal::new(codes::USAGE_ERROR, message, "", EXIT_USAGE);
    let (from, path) = parse_source(&args.src).map_err(usage)?;
    let to = parse_dest(&args.dst).map_err(usage)?;
    let copied = async {
        let here = two.link.host().await?.name.clone();
        // The one that takes it first: a pane that is not there is asked of it.
        let (mut taker, _way) = end(&two, Some(&*to), &here, Takes::Targets).await?;
        if let Some(pane) = &args.pane {
            taker.block(pane).await?;
        }
        let (mut giver, _way) = end(&two, from.as_deref(), &here, Takes::File).await?;
        copy(&mut giver, from.as_deref(), path, &mut taker).await
    };
    let late = |_| {
        let message = "the copy took too long; nothing was copied";
        Refusal::new(
            codes::TIMEOUT,
            message,
            "give it more --timeout",
            EXIT_FAILURE,
        )
    };
    let receipt = timeout(args.timeout.get(), copied).await.map_err(late)??;
    Ok(print_receipt(&args.src, &to, &receipt, args.json))
}

/// A connection to that computer's server, and the way there if it is not the
/// one of `two`, which is called `here`.
async fn end(
    two: &Two,
    computer: Option<&str>,
    here: &str,
    takes: Takes,
) -> Result<(Two, Option<Far>), Refusal> {
    let far = computer
        .filter(|name| *name != here)
        .map(|name| Far::open(name, takes, Ends::OnEvery))
        .transpose()?;
    let socket = far.as_ref().map_or(&*two.socket, Far::socket).to_owned();
    let link = connect(&socket).await?;
    let json = two.json;
    Ok((Two { link, json, socket }, far))
}

/// The server that takes it shows the file once the digest of the one that
/// gives it fits.
async fn copy(
    giver: &mut Two,
    from: Option<&str>,
    path: String,
    taker: &mut Two,
) -> Result<CopyReceipt, Refusal> {
    let extension = infer_extension(std::path::Path::new(&path));
    let upload_id = *uuid::Uuid::new_v4().as_bytes();
    let mut asked = FileAsked {
        path,
        offset: 0,
        max_bytes: u32::try_from(MAX_PUT).unwrap_or(u32::MAX),
    };
    loop {
        let piece = giver.link.read_file(&asked).await.map_err(|why| {
            let no = Refusal::from(why);
            let (what, next) = refusal_words(&asked.path, from, &no.err.message);
            Refusal::new(no.err.code, what, next, EXIT_FAILURE)
        })?;
        let next = asked.offset + piece.data.len() as u64;
        if piece.data.is_empty() && piece.sha256.is_none() {
            let message = "the file became shorter while it was read; nothing was copied";
            return Err(Refusal::new(codes::CLI_ERROR, message, "", EXIT_FAILURE));
        }
        let put = Put {
            upload_id,
            offset: asked.offset,
            extension: extension.clone(),
            data: piece.data.into(),
            sha256: piece.sha256,
        };
        let ack = taker.link.put_file(&put).await?;
        if let (Some(path), Some(sha256)) = (ack.path, piece.sha256) {
            return Ok(CopyReceipt {
                bytes: next,
                sha256,
                path,
            });
        }
        asked.offset = next;
    }
}
