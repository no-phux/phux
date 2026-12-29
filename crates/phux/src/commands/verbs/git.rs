//! `phux git`: one read of the checkout a block is in.
//!
//! The folder is the one the block's status tells, whatever kind of block it
//! is. A block that tells none is refused in the same words as 1.x.

use phux_client::blocks::{LinkError, same};
use phux_core::block::BlockKey;
use phux_protocol::checkout::{
    CheckoutAnswer, CheckoutRefusal, CheckoutRefusalCode, CheckoutRequest,
};
use phux_protocol::v2 as wire;
use phux_protocol::v2::host::{CHECKOUT, CheckoutAsked};
use serde_json::json;

use super::{Done, Refusal, Server};
use crate::commands::GitArgs;
use crate::commands::git_checkout::{report, request_of};

/// What 1.x says when a pane has not told its folder yet.
const NO_FOLDER: &str = "this terminal's working directory is not known";

pub(super) async fn run(mut server: Server, args: GitArgs) -> Done {
    let (target, request, _) = request_of(args.action);
    let found = server.block(&target).await?;
    let id = super::asks::at_of(found.alias.0);
    let Some(folder) = folder_of(&mut server, &found).await? else {
        return Ok(report(&id, &refused_folder(), server.json));
    };
    let answer = ask(&mut server, &folder, request).await?;
    Ok(report(&id, &answer, server.json))
}

fn refused_folder() -> CheckoutAnswer {
    CheckoutAnswer::Refused(CheckoutRefusal {
        code: CheckoutRefusalCode::CwdUnknown,
        message: NO_FOLDER.to_owned(),
    })
}

/// The folder the block's status tells, if it tells one.
async fn folder_of(server: &mut Server, found: &wire::Match) -> Result<Option<String>, Refusal> {
    let session = same(&found.session).map_err(LinkError::from)?;
    let key: BlockKey = same(&found.block.block).map_err(LinkError::from)?;
    server.link.watch(session).await?;
    let live = server.view()?.live_of(key);
    let directory = live.and_then(|live| live.status.as_ref()?.directory.clone());
    Ok(directory.filter(|path| !path.is_empty()))
}

async fn ask(
    server: &mut Server,
    folder: &str,
    request: CheckoutRequest,
) -> Result<CheckoutAnswer, Refusal> {
    let asked = CheckoutAsked {
        folder: folder.to_owned(),
        request,
    };
    let answer = server.link.read_host(CHECKOUT, &json!(asked)).await?;
    serde_json::from_value(answer).map_err(|why| LinkError::Nonsense(why.to_string()).into())
}
