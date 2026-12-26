//! `phux snapshot` on a 2.0 server.

use phux_client::blocks::LinkError;
use phux_client::snapshot::ScreenState;
use phux_protocol::v2 as wire;
use phux_protocol::v2::terminal::{COMMAND_JSON, GET_SCREEN, ScreenAsked};

use super::{Done, Refusal, Two, not_yet, without};
use crate::commands::SnapshotArgs;
use crate::commands::snapshot::{ReadOpts, asked, show};

pub(super) async fn run(mut two: Two, args: SnapshotArgs) -> Done {
    without(&[
        ("--rendered", args.rendered),
        ("--since-agent", args.since.since_agent),
        ("--out", args.out.is_some()),
    ])?;
    let Some(target) = args.session.clone() else {
        return Err(not_yet("`phux snapshot` without a target"));
    };
    let found = two.block(&target).await?;
    let read = ReadOpts::from(args);
    let (scrollback, format) = asked(&read);
    let screen = two
        .screen(
            &found,
            &ScreenAsked {
                scrollback,
                cells: read.cells,
                format,
            },
        )
        .await?;
    Ok(show(screen, &read, two.json))
}

impl Two {
    /// What a block shows as text, from any block that can say it.
    pub(super) async fn screen(
        &mut self,
        of: &wire::Match,
        ask: &ScreenAsked,
    ) -> Result<ScreenState, Refusal> {
        let nonsense = |why: serde_json::Error| LinkError::Nonsense(why.to_string());
        let args = serde_json::to_vec(ask).map_err(nonsense)?;
        let args = wire::Opaque::new(COMMAND_JSON, args);
        let answer = self.link.read_block(of.block, GET_SCREEN, args).await?;
        Ok(serde_json::from_slice(&answer.bytes).map_err(nonsense)?)
    }
}
