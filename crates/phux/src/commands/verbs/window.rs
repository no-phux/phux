//! `phux spawn --app NAME` and `--display`: programs with windows, on a screen
//! that is a block.

use std::collections::BTreeMap;
use std::path::PathBuf;

use phux_client::blocks::{LinkError, same};
use phux_client_core::blocks::{Opening, Request};
use phux_core::block::{Block, BlockKey, CloseTarget, PlaceAt, Side};
use phux_protocol::v2 as wire;
use phux_window::{ENDS_WITH, ENV, FORMAT, Of, Open, Options};
use serde::Deserialize;
use serde_json::json;

use super::open::{Made, ToMake, make_terminal};
use super::{EXIT_USAGE, Refusal, Server, codes};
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

/// What somebody has in front of them at that computer.
pub(super) fn shown(name: &str) -> Result<Opening, Refusal> {
    let (what, which) = name.split_once(':').unwrap_or((name, ""));
    let which = (!which.is_empty()).then(|| which.to_owned());
    if what == "screen" {
        return Ok(phux_window::screen(&Of { of: which })?);
    }
    if what.is_empty() {
        return Err(Refusal::new(
            codes::USAGE_ERROR,
            "that names no window",
            "name a screen, as `screen`, or on a Mac a program that is open, as `Safari` or `Safari:TITLE`",
            EXIT_USAGE,
        ));
    }
    Ok(phux_window::window(&Open {
        program: what.to_owned(),
        title: which,
    })?)
}

/// How to be on a screen.
#[derive(Deserialize)]
struct Way {
    env: BTreeMap<String, String>,
}

/// A terminal, and right of it the screen on which all opens that is started in
/// it. The screen goes with the terminal.
pub(super) async fn with_a_screen(server: &mut Server, want: ToMake) -> Result<Made, Refusal> {
    let mut screen = phux_window::app(&Options::default())?;
    screen.block.notices = want.notices;
    screen.block.parent = want.parent;
    let screen = Request::open(&screen, want.at?, None);
    let applied = server.make(None, &screen).await?;
    let screen = applied.blocks.first().map(|made| made.block);
    let screen = screen.ok_or_else(|| LinkError::Nonsense("no screen was made".to_owned()))?;
    let key: BlockKey = same(&screen.block).map_err(LinkError::from)?;
    // It waits until the screen is there, and says why if it is not.
    let made = match server.made(&applied).await {
        Ok(_) => {
            let at = Ok(PlaceAt::Beside {
                block: key,
                side: Side::Left,
                share: None,
            });
            in_front(server, screen, ToMake { at, ..want }).await
        }
        Err(why) => Err(why),
    };
    if made.is_err() {
        closes(server, key).await;
    }
    made
}

/// Take away again what was made for nothing.
async fn closes(server: &mut Server, block: BlockKey) {
    let close = Request::close(CloseTarget::Block(block), 0);
    drop(server.link.done(&close).await);
}

/// The terminal, on that screen.
async fn in_front(
    server: &mut Server,
    screen: wire::BlockRef,
    mut want: ToMake,
) -> Result<Made, Refusal> {
    let nonsense = |why: serde_json::Error| LinkError::Nonsense(why.to_string());
    let nothing = wire::Opaque::new(FORMAT, b"{}".to_vec());
    let way = server.link.read_block(screen, ENV, nothing).await?;
    let way: Way = serde_json::from_slice(&way.bytes).map_err(nonsense)?;
    want.env.extend(way.env);
    let made = make_terminal(server, want).await?;
    let is_it = |block: &&Block| Some(u64::from(block.alias.0)) == made.terminal_id;
    let terminal = server.view()?.blocks().find(is_it).map(|block| block.key);
    let Some(terminal) = terminal else {
        // It has ended already, and what it left open is still to be seen.
        return Ok(made);
    };
    let with = json!({"block": terminal}).to_string().into_bytes();
    let with = wire::Opaque::new(FORMAT, with);
    let tied = server.link.call_block(screen, ENDS_WITH, with, false).await;
    if let Err(why) = tied {
        // Without its screen it would only be in the way.
        closes(server, terminal).await;
        return Err(why.into());
    }
    Ok(made)
}
