//! What `phux search` asks a 2.0 server for, and what it makes of the pages.

use phux_protocol::search::{
    MAX_SEARCH_HITS, SearchHit, SearchPage, SearchQuery, SearchSkipReason,
};
use phux_protocol::v2::BlockRef;
use phux_protocol::v2::host::SearchAsked;

use crate::search::{Hit, clip};

/// Hits kept from any one block, so one noisy block cannot fill the list.
const HITS_PER_BLOCK: u16 = 20;

/// A search that a server makes, page by page.
#[derive(Debug)]
pub struct Pages {
    query: SearchAsked,
    hits: Vec<Hit>,
    /// The place of the last hit, and the matches in it so far.
    counted: (u16, u32),
    silent: Vec<u16>,
}

impl Pages {
    /// To look for `pattern` in `places`. `None` when no server would.
    #[must_use]
    pub fn new(places: Vec<BlockRef>, pattern: &str) -> Option<Self> {
        let query = SearchQuery {
            panes: places,
            text: pattern.to_owned(),
            exact: true,
            each: HITS_PER_BLOCK,
            limit: MAX_SEARCH_HITS,
            after: None,
        };
        query.is_valid().then_some(Self {
            query,
            hits: Vec::new(),
            counted: (0, 0),
            silent: Vec::new(),
        })
    }

    /// What to ask now.
    #[must_use]
    pub const fn query(&self) -> &SearchAsked {
        &self.query
    }

    /// Take the answer, and say whether there is more to ask for. `name` is
    /// what the block at a place is called, and its session.
    pub fn take(
        &mut self,
        page: SearchPage,
        name: impl Fn(usize) -> (String, Option<String>),
    ) -> bool {
        for hit in page.hits {
            let place = usize::from(hit.pane);
            if place < self.query.panes.len() {
                let (id, session) = name(place);
                let hit = self.read(&hit, id, session);
                self.hits.push(hit);
            }
        }
        let silent = page
            .skipped
            .iter()
            .filter(|one| one.why == SearchSkipReason::Silent);
        self.silent.extend(silent.map(|one| one.pane));
        let place = page.next.map(|at| (at.pane, at.up));
        // An answer always gets on. One that does not would go on for ever.
        let gets_on = place > self.query.after.map(|at| (at.pane, at.up));
        self.query.after = page.next;
        gets_on && self.query.is_valid()
    }

    fn read(&mut self, hit: &SearchHit, pane: String, session: Option<String>) -> Hit {
        if self.counted.0 != hit.pane {
            self.counted = (hit.pane, 0);
        }
        let nth = self.counted.1;
        self.counted.1 = nth.saturating_add(hit.count);
        let at = hit.text.floor_char_boundary(usize::from(hit.at));
        let end = hit.text.floor_char_boundary(at + self.query.text.len());
        Hit {
            pane,
            session,
            lines_up: hit.up,
            nth,
            text: clip(&hit.text, at, end - at),
        }
    }

    /// The places that did not answer in time, as one that starts a client.
    pub fn silent(&self) -> impl Iterator<Item = usize> + '_ {
        self.silent.iter().map(|place| usize::from(*place))
    }

    /// What was found, place by place.
    #[must_use]
    pub fn into_hits(self) -> Vec<Hit> {
        self.hits
    }
}

/// The `limit` hits that are nearest to the end of their pane, those first.
#[must_use]
pub fn newest(mut hits: Vec<Hit>, limit: usize) -> Vec<Hit> {
    // Stable: equal distances keep the listing's pane order.
    hits.sort_by_key(|hit| hit.lines_up);
    hits.truncate(limit);
    hits
}

#[cfg(test)]
mod tests {
    use phux_protocol::search::SearchAt;
    use phux_protocol::v2::{BlockKey, HostKey};

    use super::*;

    fn block(n: u8) -> BlockRef {
        BlockRef {
            host: HostKey::from_bytes([1; 16]),
            block: BlockKey::from_bytes([n; 16]),
        }
    }

    fn page(hits: &[(u16, u32, u32)], next: Option<(u16, u32)>) -> SearchPage {
        let hit = |&(pane, up, count)| SearchHit {
            pane,
            up,
            text: "é err".to_owned(),
            at: 3,
            count,
        };
        SearchPage {
            hits: hits.iter().map(hit).collect(),
            next: next.map(|(pane, up)| SearchAt {
                pane,
                up,
                ..SearchAt::default()
            }),
            ..SearchPage::default()
        }
    }

    /// Matches are counted through the pages of a pane and from 0 in the next.
    /// A server that does not get on is not asked again, and a place that it
    /// was not asked about is nothing.
    #[test]
    fn pages_are_one_search() -> Result<(), &'static str> {
        let name = |place: usize| (format!("@{}", place + 7), None);
        let mut pages = Pages::new(vec![block(7), block(8)], "err").ok_or("refused")?;
        assert!(pages.take(page(&[(0, 4, 2)], Some((0, 256))), name));
        assert_eq!(pages.query().after.map(|at| at.up), Some(256));
        assert!(!pages.take(
            page(&[(0, 300, 1), (1, 0, 1), (9, 0, 1)], Some((0, 256))),
            name
        ));
        let hits = pages.into_hits();
        let read: Vec<_> = hits
            .iter()
            .map(|hit| (&*hit.pane, hit.lines_up, hit.nth))
            .collect();
        assert_eq!(read, [("@7", 4, 0), ("@7", 300, 2), ("@8", 0, 0)]);
        assert_eq!(newest(hits, 1)[0].pane, "@8");
        assert!(Pages::new(vec![block(7)], "two\nlines").is_none());
        Ok(())
    }
}
