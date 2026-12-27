//! `phux spawn --app NAME` and `--display`: programs with windows, on a screen
//! that is a block.

use std::collections::BTreeMap;
use std::path::PathBuf;

use phux_client::blocks::{LinkError, same};
use phux_client_core::blocks::{Opening, Request};
use phux_core::block::{Block, BlockKey, CloseTarget, PlaceAt, Side};
use phux_protocol::v2 as wire;
use phux_window::{ENDS_WITH, ENV, FORMAT, Options};
use serde::Deserialize;
use serde_json::json;

use super::open::{Made, ToMake, make_terminal};
use super::{Refusal, Two};
use crate::commands::attach::far;

/// A program with windows, on a screen of its own.
pub(super) fn app(
    name: String,
    args: Vec<String>,
    cwd: Option<String>,
) -> Result<Opening, LinkError> {
    // A folder of this computer means nothing on another.
    let here = || {
        std::env::current_dir()
            .ok()
            .filter(|_| far::asked().is_none())
    };
    phux_window::app(&Options {
        argv: std::iter::once(name).chain(args).collect(),
        cwd: cwd.map(PathBuf::from).or_else(here),
        env: BTreeMap::new(),
    })
}

/// How to be on a screen.
#[derive(Deserialize)]
struct Way {
    env: BTreeMap<String, String>,
}

/// A terminal, and right of it the screen on which all opens that is started in
/// it. The screen goes with the terminal.
pub(super) async fn with_a_screen(two: &mut Two, want: ToMake) -> Result<Made, Refusal> {
    let screen = Request::open(&phux_window::app(&Options::default())?, want.at?, None);
    let applied = two.make(None, &screen).await?;
    let screen = applied.blocks.first().map(|made| made.block);
    let screen = screen.ok_or_else(|| LinkError::Nonsense("no screen was made".to_owned()))?;
    let key: BlockKey = same(&screen.block).map_err(LinkError::from)?;
    // It waits until the screen is there, and says why if it is not.
    let made = match two.made(&applied).await {
        Ok(_) => {
            let at = Ok(PlaceAt::Beside {
                block: key,
                side: Side::Left,
                share: None,
            });
            in_front(two, screen, ToMake { at, ..want }).await
        }
        Err(why) => Err(why),
    };
    if made.is_err() {
        let close = Request::close(CloseTarget::Block(key), 0);
        drop(two.link.done(&close).await);
    }
    made
}

/// The terminal, on that screen.
async fn in_front(
    two: &mut Two,
    screen: wire::BlockRef,
    mut want: ToMake,
) -> Result<Made, Refusal> {
    let nonsense = |why: serde_json::Error| LinkError::Nonsense(why.to_string());
    let nothing = wire::Opaque::new(FORMAT, b"{}".to_vec());
    let way = two.link.read_block(screen, ENV, nothing).await?;
    let way: Way = serde_json::from_slice(&way.bytes).map_err(nonsense)?;
    want.env.extend(way.env);
    let made = make_terminal(two, want).await?;
    let is_it = |block: &&Block| Some(u64::from(block.alias.0)) == made.terminal_id;
    let terminal = two.view()?.blocks().find(is_it).map(|block| block.key);
    let Some(terminal) = terminal else {
        // It has ended already, and what it left open is still to be seen.
        return Ok(made);
    };
    let with = json!({"block": terminal}).to_string().into_bytes();
    let with = wire::Opaque::new(FORMAT, with);
    two.link.call_block(screen, ENDS_WITH, with, false).await?;
    Ok(made)
}
