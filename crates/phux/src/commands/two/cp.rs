//! `phux cp` between 2.0 servers. The file is for the computer it goes to, so
//! nothing has to run there. One piece at a time is held here.

use phux_client::blocks::LinkError;
use phux_client::copy::CopyReceipt;
use phux_client::upload::infer_extension;
use phux_config::socket::{default_socket_path, same_socket};
use phux_protocol::v2::host::{FileAsked, MAX_PUT, Put};
use tokio::task::spawn_blocking;
use tokio::time::timeout;

use super::place::linked_there;
use super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Two, codes, connect};
use crate::commands::CpArgs;
use crate::commands::attach::far::{self, Ends, Far, Takes};
use crate::commands::cp::{parse_dest, parse_source, print_receipt};
use crate::commands::download::refusal_words;

/// The computer and the path of the file, and the computer it goes to.
pub(super) fn ends(args: &CpArgs) -> Result<((Option<String>, String), String), Refusal> {
    let usage = |message| Refusal::new(codes::USAGE_ERROR, message, "", EXIT_USAGE);
    let from = parse_source(&args.src).map_err(usage)?;
    Ok((from, parse_dest(&args.dst).map_err(usage)?))
}

pub(super) async fn run(mut two: Two, args: CpArgs) -> Done {
    let ((from, path), to) = ends(&args)?;
    let copied = async {
        let here = two.link.host().await?.name.clone();
        // The one that takes it first: a pane that is not there is asked of it.
        let (mut taker, _way) = end(&two, Some(&*to), &here, Takes::Targets).await?;
        if let Some(pane) = &args.pane {
            let plain = far::halves(pane).filter(|(computer, _)| *computer == to);
            let pane = plain.map_or_else(|| pane.clone(), |(_, there)| there);
            taker.block(&pane).await?;
        }
        let (mut giver, _way) = end(&two, from.as_deref(), &here, Takes::Nothing).await?;
        copy(&mut giver, from.as_deref(), path, &mut taker).await
    };
    let late = |_| {
        let message = "the copy took too long; the file may be there, or not";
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

/// A connection to that computer's server, and the way there if this side opens
/// it. The one of `two` is called `here`; if it is another than this
/// computer's own, a name means what it means there.
async fn end(
    two: &Two,
    computer: Option<&str>,
    here: &str,
    takes: Takes,
) -> Result<(Two, Option<Far>), Refusal> {
    let is_own = same_socket(&two.socket, &default_socket_path());
    let far = match computer.map(str::to_owned) {
        Some(name) if is_own && (far::is_dialed(&name)? || name != here) => {
            // It may take long, and nothing else would stop at the deadline.
            let way = spawn_blocking(move || Far::open(&name, takes, Ends::OnEvery)).await;
            let gone = |_| Refusal::new(codes::CLI_ERROR, "no way was made", "", EXIT_FAILURE);
            Some(way.map_err(gone)??)
        }
        Some(name) if name != here => return Ok((linked_there(two, &name).await?, None)),
        _ => None,
    };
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
        if ack.next_offset != next {
            let why = "the server's answer does not fit what was sent".to_owned();
            return Err(LinkError::Nonsense(why).into());
        }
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
