//! `phux git` on a 2.0 server: one read of the checkout a block is in.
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

use super::{Done, Refusal, Two};
use crate::commands::GitArgs;
use crate::commands::git_checkout::{report, request_of};

/// What 1.x says when a pane has not told its folder yet.
const NO_FOLDER: &str = "this terminal's working directory is not known";

pub(super) async fn run(mut two: Two, args: GitArgs) -> Done {
    let (target, request, _) = request_of(args.action);
    let found = two.block(&target).await?;
    let id = format!("@{}", found.alias.0);
    let Some(folder) = folder_of(&mut two, &found).await? else {
        return Ok(report(&id, &refused_folder(), two.json));
    };
    let answer = ask(&mut two, &folder, request).await?;
    Ok(report(&id, &answer, two.json))
}

fn refused_folder() -> CheckoutAnswer {
    CheckoutAnswer::Refused(CheckoutRefusal {
        code: CheckoutRefusalCode::CwdUnknown,
        message: NO_FOLDER.to_owned(),
    })
}

/// The folder the block's status tells, if it tells one.
async fn folder_of(two: &mut Two, found: &wire::Match) -> Result<Option<String>, Refusal> {
    let session = same(&found.session).map_err(LinkError::from)?;
    let key: BlockKey = same(&found.block.block).map_err(LinkError::from)?;
    two.link.watch(session).await?;
    let live = two.view()?.live_of(key);
    let directory = live.and_then(|live| live.status.as_ref()?.directory.clone());
    Ok(directory.filter(|path| !path.is_empty()))
}

async fn ask(
    two: &mut Two,
    folder: &str,
    request: CheckoutRequest,
) -> Result<CheckoutAnswer, Refusal> {
    let asked = CheckoutAsked {
        folder: folder.to_owned(),
        request,
    };
    let answer = two.link.read_host(CHECKOUT, &json!(asked)).await?;
    serde_json::from_value(answer).map_err(|why| LinkError::Nonsense(why.to_string()).into())
}
