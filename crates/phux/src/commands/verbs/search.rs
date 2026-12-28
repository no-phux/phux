//! `phux search`: in every block that has text, whatever it is.

use phux_client::blocks::search::{Pages, newest};
use phux_client::blocks::{LinkError, row};
use phux_client_core::blocks::SessionView;
use phux_protocol::search::{MAX_SEARCH_PANES, SearchPage};
use phux_protocol::v2 as wire;
use phux_protocol::v2::host::{SEARCH, SearchAsked};

use super::{Done, Refusal, Server};
use crate::commands::SearchArgs;
use crate::commands::search::print;

/// What a block to look in is called, and its session.
type Name = (String, Option<String>);

pub(super) async fn run(mut server: Server, args: SearchArgs) -> Done {
    if args.pattern.is_empty() {
        return Ok(print(server.json, &[]));
    }
    let (blocks, names): (Vec<_>, Vec<_>) = server.places().await?.into_iter().unzip();
    let mut hits = Vec::new();
    let mut silent = 0;
    let all = blocks
        .chunks(MAX_SEARCH_PANES)
        .zip(names.chunks(MAX_SEARCH_PANES));
    for (blocks, names) in all {
        let Some(mut pages) = Pages::new(blocks.to_vec(), &args.pattern) else {
            let message = "a search is for a short text on one line";
            return Err(Refusal::new(
                super::codes::USAGE_ERROR,
                message,
                "",
                super::EXIT_USAGE,
            ));
        };
        while pages.take(server.page(pages.query()).await?, |place| {
            names[place].clone()
        }) {}
        silent += pages.silent().count();
        hits.extend(pages.into_hits());
    }
    if silent > 0 {
        warn!("{silent} blocks did not answer in time and were left out");
    }
    Ok(print(server.json, &newest(hits, args.limit)))
}

impl Server {
    /// Every block of this host.
    async fn places(&mut self) -> Result<Vec<(wire::BlockRef, Name)>, Refusal> {
        let host = self.link.host().await?;
        let mut places = Vec::new();
        for line in host.sessions.iter().filter(|line| line.host == host.host) {
            self.watch(line).await?;
            let view = self.link.mirror().view();
            for block in view.into_iter().flat_map(SessionView::blocks) {
                let name = view
                    .and_then(|view| row(view, block.key).at)
                    .unwrap_or_default();
                let session = Some(line.session.name.clone());
                places.push((self.link.block(block.key)?, (name, session)));
            }
        }
        Ok(places)
    }

    async fn page(&mut self, query: &SearchAsked) -> Result<SearchPage, Refusal> {
        let nonsense = |why: serde_json::Error| LinkError::Nonsense(why.to_string());
        let args = serde_json::to_value(query).map_err(nonsense)?;
        let page = self.link.read_host(SEARCH, &args).await?;
        Ok(serde_json::from_value(page).map_err(nonsense)?)
    }
}
