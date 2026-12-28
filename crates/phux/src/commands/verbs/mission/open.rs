//! `phux mission board`: the board as a block.

use phux_client::blocks::{LinkError, same};
use phux_client_core::blocks::Opening;
use phux_config::loader::config_path;
use phux_core::block::{FlavorRef, Opaque, PlaceAt};
use phux_plugin::{LaunchMode, list_launchable};
use phux_protocol::v2 as wire;

use super::super::open::{Made, beside, put, say_made};
use super::super::{Done, EXIT_USAGE, Refusal, Server, codes};
use super::creator::{BOARD, CREATOR, FORMAT, Options};
use super::record::Mission;
use crate::commands::SpawnSplit;
use crate::commands::attach::far;
use crate::output::quoted;

/// What clients call it in their lists.
const NAME: &str = "Mission board";

/// The integration that is meant: the named one, else the only one.
fn agent(named: Option<String>) -> Result<Option<String>, Refusal> {
    let refused = |message: String| {
        let remedy = "`phux launch --list` names them";
        Refusal::new(codes::USAGE_ERROR, message, remedy, EXIT_USAGE)
    };
    let all = match list_launchable(&config_path(), LaunchMode::Terminal) {
        Ok(all) => all,
        // The board shows as much without a button to start one.
        Err(_) if named.is_none() => return Ok(None),
        Err(why) => return Err(refused(why.to_string())),
    };
    let mut ids = all.into_iter().map(|one| one.integration_id);
    let Some(named) = named else {
        return Ok(ids.next().filter(|_| ids.next().is_none()));
    };
    if ids.any(|id| id == named) {
        return Ok(Some(named));
    }
    Err(refused(format!(
        "there is no integration {}",
        quoted(&named)
    )))
}

/// The integration to start when none is named.
pub(super) fn only_agent() -> Result<String, Refusal> {
    let refused = |message: String, remedy| {
        let code = codes::USAGE_ERROR;
        Err(Refusal::new(code, message, remedy, EXIT_USAGE))
    };
    if far::asked().is_some() {
        let message = "say which agent does it".to_owned();
        return refused(message, "`phux launch --list` there names them");
    }
    let all = match list_launchable(&config_path(), LaunchMode::Terminal) {
        Ok(all) => all,
        Err(why) => return refused(why.to_string(), "`phux launch --list` names them"),
    };
    let mut ids: Vec<_> = all.into_iter().map(|one| one.integration_id).collect();
    match ids.len() {
        1 => Ok(ids.swap_remove(0)),
        0 => refused(
            "no agent integrations are enabled".to_owned(),
            "`phux config distro use starter` turns on those that come with phux",
        ),
        _ => refused(
            format!("say which agent does it: {}", ids.join(", ")),
            "`phux mission start N INTEGRATION`",
        ),
    }
}

fn opening(options: &Options) -> Result<Opening, LinkError> {
    let broken = |why: &dyn std::fmt::Display| LinkError::Nonsense(why.to_string());
    let made_by = FlavorRef {
        creator: CREATOR.parse().map_err(|why| broken(&why))?,
        flavor: BOARD.parse().map_err(|why| broken(&why))?,
        from: None,
        base: None,
    };
    let bytes = serde_json::to_vec(options).map_err(|why| broken(&why))?;
    let options = Opaque {
        format: FORMAT.into(),
        bytes: bytes.into(),
    };
    let mut opening = Opening::new(made_by, options);
    opening.block.name = Some(NAME.to_owned());
    Ok(opening)
}

/// Open a board where `phux mission board` puts it.
pub(super) async fn made(
    server: &mut Server,
    mission: &Mission,
    with: Option<String>,
) -> Result<wire::BlockRef, Refusal> {
    let made = open(server, mission, with).await?.0;
    let at = made.terminal_id.map_or_default(|id| format!("@{id}"));
    Ok(server.block(&at).await?.block)
}

async fn open(
    server: &mut Server,
    mission: &Mission,
    with: Option<String>,
) -> Result<(Made, Options), Refusal> {
    // Programs and folders here say nothing of another computer.
    let is_here = far::asked().is_none();
    let options = Options {
        with: if is_here { agent(with)? } else { with },
        folder: std::env::current_dir().ok().filter(|_| is_here),
    };
    let own = server.own_block().await?;
    let at = if own.is_some_and(|own| own.session == mission.at) {
        beside(server, ".", SpawnSplit::Vertical, 0.5).await
    } else {
        Ok(PlaceAt::NewTab {
            session: same(&mission.at).map_err(LinkError::from)?,
            index: None,
            name: None,
        })
    };
    let made = put(server, opening(&options)?, None, at).await?;
    Ok((made, options))
}

pub(super) async fn board(mut server: Server, mission: &Mission, with: Option<String>) -> Done {
    let (made, options) = open(&mut server, mission, with).await?;
    if options.with.is_none() && !server.json {
        hint!("`--with INTEGRATION` gives it a button that starts an agent");
    }
    Ok(say_made(&server, made))
}
