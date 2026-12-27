//! `phux mission board`: the board as a block.

use phux_client::blocks::{LinkError, same};
use phux_client_core::blocks::Opening;
use phux_config::loader::config_path;
use phux_core::block::{FlavorRef, Opaque, PlaceAt};
use phux_plugin::{LaunchMode, list_launchable};

use super::super::open::{beside, put, say_made};
use super::super::{Done, EXIT_USAGE, Refusal, Two, codes};
use super::creator::{BOARD, CREATOR, FORMAT, Options};
use super::record::Mission;
use crate::commands::SpawnSplit;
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

pub(super) async fn board(mut two: Two, mission: &Mission, with: Option<String>) -> Done {
    // Programs and folders here say nothing of another computer.
    let is_here = crate::commands::attach::far::asked().is_none();
    let options = Options {
        with: if is_here { agent(with)? } else { with },
        folder: std::env::current_dir().ok().filter(|_| is_here),
    };
    let own = two.own_block().await?;
    let at = if own.is_some_and(|own| own.session == mission.at) {
        beside(&mut two, ".", SpawnSplit::Vertical, 0.5).await
    } else {
        Ok(PlaceAt::NewTab {
            session: same(&mission.at).map_err(LinkError::from)?,
            index: None,
            name: None,
        })
    };
    let made = put(&mut two, opening(&options)?, None, at).await?;
    if options.with.is_none() && !two.json {
        hint!("`--with INTEGRATION` gives it a button that starts an agent");
    }
    Ok(say_made(&two, made))
}
