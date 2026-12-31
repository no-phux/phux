//! `phux cp` between servers. The file is for the computer it goes to, so
//! nothing has to run there. One piece at a time is held here.

use phux_client::blocks::LinkError;
use phux_client::copy::CopyReceipt;
use phux_client::upload::infer_extension;
use phux_config::socket::{default_socket_path, same_socket};
use phux_protocol::v2::host::{FileAsked, MAX_PUT, Put};
use phux_protocol::wire::frame::{FileChunk, MAX_FILE_UPLOAD_SIZE};
use tokio::task::spawn_blocking;
use tokio::time::timeout;

use super::pieces::End;
use super::place::linked_there;
use super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Server, codes, connect};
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

pub(super) async fn run(mut server: Server, args: CpArgs) -> Done {
    let ((from, path), to) = ends(&args)?;
    let copied = async {
        let here = server.link.host().await?.name.clone();
        // The one that takes it first: a pane that is not there is asked of it.
        let mut taker = end(&server, Some(&*to), &here, Takes::Targets).await?;
        if let Some(pane) = &args.pane {
            let plain = far::halves(pane).filter(|(computer, _)| *computer == to);
            let pane = plain.map_or_else(|| pane.clone(), |(_, there)| there);
            taker.server.block(&pane).await?;
        }
        let mut giver = end(&server, from.as_deref(), &here, Takes::Nothing).await?;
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

/// The server of that computer. The one of `server` is called `here`; if it is
/// another than this computer's own, a name means what it means there.
async fn end(
    server: &Server,
    computer: Option<&str>,
    here: &str,
    takes: Takes,
) -> Result<End, Refusal> {
    let is_own = same_socket(&server.socket, &default_socket_path());
    let far = match computer.map(str::to_owned) {
        Some(name) if is_own && (far::is_dialed(&name)? || name != here) => {
            // It may take long, and nothing else would stop at the deadline.
            let way = spawn_blocking(move || Far::open(&name, takes, Ends::OnEvery)).await;
            let gone = |_| Refusal::new(codes::CLI_ERROR, "no way was made", "", EXIT_FAILURE);
            Some(way.map_err(gone)??)
        }
        Some(name) if name != here => {
            return Ok(End::passed_to(linked_there(server, &name).await?, name));
        }
        _ => None,
    };
    let socket = far.as_ref().map_or(&*server.socket, Far::socket).to_owned();
    let link = connect(&socket).await?;
    let json = server.json;
    let server = Server {
        link,
        json,
        socket,
        waits: false,
    };
    Ok(End::new(server, far))
}

/// The server that takes it shows the file once the digest of the one that
/// gives it fits.
async fn copy(
    giver: &mut End,
    from: Option<&str>,
    path: String,
    taker: &mut End,
) -> Result<CopyReceipt, Refusal> {
    let mut put = Put {
        upload_id: *uuid::Uuid::new_v4().as_bytes(),
        offset: 0,
        extension: infer_extension(std::path::Path::new(&path)),
        data: Vec::new().into(),
        sha256: None,
    };
    let mut asked = FileAsked {
        path,
        offset: 0,
        max_bytes: u32::try_from(MAX_PUT).unwrap_or(u32::MAX),
    };
    loop {
        let piece = match piece(giver, from, &asked).await {
            Ok(piece) => piece,
            Err(why) => {
                if put.offset > 0 {
                    taker.forget(put).await;
                }
                return Err(why);
            }
        };
        let next = asked.offset + piece.data.len() as u64;
        put.data = piece.data.into();
        put.sha256 = piece.sha256;
        let ack = taker.put(&put).await?;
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
        put.offset = next;
    }
}

/// The next piece of a file that can be copied.
async fn piece(
    giver: &mut End,
    from: Option<&str>,
    asked: &FileAsked,
) -> Result<FileChunk, Refusal> {
    let refuse = |message| Err(Refusal::new(codes::CLI_ERROR, message, "", EXIT_FAILURE));
    let piece = giver.read(asked).await.map_err(|why| {
        let no = Refusal::from(why);
        let (what, next) = refusal_words(&asked.path, from, &no.err.message);
        Refusal::new(no.err.code, what, next, EXIT_FAILURE)
    })?;
    if piece.size > MAX_FILE_UPLOAD_SIZE {
        return refuse("the file is larger than the 64 MiB that can be copied");
    }
    if asked.offset > piece.size || piece.data.is_empty() && piece.sha256.is_none() {
        return refuse("the file became shorter while it was read; nothing was copied");
    }
    Ok(piece)
}
