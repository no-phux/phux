//! Blocks that show a text.

use phux_core::SessionKey;
use phux_core::block::BlockKey;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::FromClient;
use phux_protocol::v2::server::{CutBegin, CutChunk, CutReady, Resolved, ViewOpened};

use super::{Scene, stream};

/// Whose phone it is.
pub(super) fn owner() -> wire::Attribution {
    let owner = wire::Party::Principal(wire::PrincipalId::Owner.into());
    wire::Attribution {
        party: owner.into(),
        evidence: wire::Evidence::Issued.into(),
        label: None,
    }
}

impl Scene {
    /// Answer which block some words mean: on `host`, where that is another
    /// computer, or none.
    pub(crate) fn finds(&self, request: u32, found: Option<([u8; 16], SessionKey, BlockKey)>) {
        let one = found.map(|(host, session, block)| {
            wire::Kept::from(wire::Match {
                block: super::super::block_ref(wire::HostKey::from_bytes(host), block),
                alias: wire::Alias(7),
                name: None,
                session: wire::SessionKey::from_bytes(*session.as_bytes()),
                made_by: wire::FlavorRef {
                    creator: super::BOARD.parse().unwrap(),
                    flavor: "plain".parse().unwrap(),
                    from: None,
                    base: None,
                }
                .into(),
            })
        });
        self.stand_in.says(Resolved {
            request_id: request,
            matches: Box::new(wire::Matches {
                blocks: one.into_iter().collect(),
                extra: wire::Extra::new(),
            }),
            more: None,
        });
    }

    /// Answer the views that were asked for since with `text` in `format`,
    /// the only thing there is to see. Nothing is typed into it.
    pub(crate) fn shows_text(&mut self, format: &str, text: &str) {
        for message in self.asked().1 {
            let FromClient::ViewOpen(open) = message else {
                continue;
            };
            assert!(open.output.is_empty(), "only the server knows its name");
            assert!(open.formats.iter().any(|one| one == format), "{open:?}");
            self.streams += 1;
            self.stand_in.says(ViewOpened {
                request_id: open.request_id,
                stream: stream(self.streams),
                delivery: wire::DeliveryKind::Snapshot,
                format: format.to_owned(),
                run: wire::RunId(1),
                input: Vec::new(),
                log: None,
            });
        }
        self.writes_text(format, text);
    }

    /// A newer one, in two parts.
    pub(crate) fn writes_text(&self, format: &str, text: &str) {
        let (stream, cut) = (stream(self.streams), 1);
        self.stand_in.says(CutBegin {
            stream,
            cut,
            after: 0,
            size: None,
            format: format.into(),
            leaves_out: None,
        });
        let halves = text.as_bytes().split_at(text.len() / 2);
        for (index, half) in [(0, halves.0), (1, halves.1)] {
            self.stand_in.says(CutChunk {
                stream,
                cut,
                index,
                bytes: wire::Data(half.to_vec().into()),
            });
        }
        self.stand_in.says(CutReady { stream, cut });
    }
}
