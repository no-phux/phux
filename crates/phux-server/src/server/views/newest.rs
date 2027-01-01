//! Views of an output that shows only its newest, and how a picture is sent.

use bytes::Bytes;
use phux_core::block::{BlockKey, RunId};
use phux_protocol::ids::StreamId;
use phux_protocol::v2 as wire;
use phux_protocol::v2::server::{CutBegin, CutChunk, CutReady};
use phux_resource::creator::{Body, Delivery, RunAt, Size, Tag};

use super::{Pace, State, View};
use crate::server::client::Client;
use crate::server::host::Server;
use crate::server::same;
use crate::server::sizes::ViewId;

/// A picture for one view.
pub(super) struct Whole<'a> {
    pub(super) cut: u32,
    pub(super) after: u64,
    pub(super) size: Option<Size>,
    pub(super) format: &'a Tag,
    pub(super) leaves_out: bool,
    pub(super) body: &'a Body,
    /// It goes before large ones, as text does.
    pub(super) as_text: bool,
}

impl Whole<'_> {
    /// In pieces, so that what is typed does not wait for all of a large one.
    pub(super) fn send(&self, client: &Client, stream: StreamId) {
        let cut = self.cut;
        client.out.say(CutBegin {
            stream,
            cut,
            after: self.after,
            size: self.size.map(same::size),
            format: self.format.as_str().into(),
            leaves_out: self.leaves_out.then_some(true),
        });
        let body = Bytes::clone(self.body);
        for (index, from) in (0..body.len()).step_by(client.chunk).enumerate() {
            let to = body.len().min(from + client.chunk);
            let part = CutChunk {
                stream,
                cut,
                index: u32::try_from(index).unwrap_or(u32::MAX),
                bytes: wire::Data(body.slice(from..to)),
            };
            if self.as_text {
                client.out.say(part);
            } else {
                client.out.say_picture(part);
            }
        }
        client.out.say(CutReady { stream, cut });
    }
}

impl Server {
    /// Whether its picture was asked for after the size that is drawn now.
    pub(super) fn is_sized(&self, id: ViewId) -> bool {
        let view = self.views.all.get(&id);
        view.is_some_and(|view| {
            let due = self.sizes.due(view.block);
            due.is_some() && view.had.of == due
        })
    }

    /// An output that shows only its newest has a new one.
    pub(in crate::server) fn renewed(&mut self, at: RunAt, output: &Tag) {
        for id in self.views.of_block(at.block, Some(at.run)) {
            let view = self.views.all.get(&id);
            if view.is_some_and(|view| view.output == *output) {
                self.renew(id);
            }
        }
    }

    /// A client is done with a picture, and may get the next.
    pub(in crate::server) fn shown(&mut self, id: ViewId, cut: u32) {
        // It crossed the end of the view, or nothing is paced here.
        let pace = self.views.all.get_mut(&id);
        if let Some(pace) = pace.and_then(|view| view.pace.as_mut()) {
            pace.shown(cut);
            self.renew(id);
        }
    }

    /// A view came or went. Its creator learns when that was the first or the
    /// last look at the output. One of a run that is over looks at nothing
    /// that is still drawn.
    pub(in crate::server) fn looks(&mut self, view: &View, came: bool) {
        let block = self.views.of_block(view.block, Some(view.run));
        let mut same = block.iter().filter_map(|id| self.views.all.get(id));
        let others = same.any(|other| other.output == view.output);
        if !others && view.ending.is_none() {
            self.registry
                .watched(view.block, view.run, &view.output, came);
        }
    }

    /// A run was taken up, by a creator that may be another one.
    pub(in crate::server) fn tell_watched(&mut self, block: BlockKey, run: RunId) {
        let Some(flavor) = self.registry.flavor_of(block) else {
            return;
        };
        let drawn = flavor
            .outputs
            .iter()
            .filter(|output| output.delivery != Delivery::Log);
        let views = self.views.of_block(block, Some(run));
        let views: Vec<_> = views
            .iter()
            .filter_map(|id| self.views.all.get(id))
            .collect();
        let watched: Vec<_> = drawn
            .map(|output| {
                let is_watched = views.iter().any(|view| view.output == output.name);
                (output.name.clone(), is_watched)
            })
            .collect();
        for (output, watched) in watched {
            self.registry.watched(block, run, &output, watched);
        }
    }

    /// Send the newest to a view that has an older one. A client that reads
    /// slowly gets it once it has caught up, and never hears of those between.
    pub(super) fn renew(&mut self, id: ViewId) {
        let is_after = self.views.is_after(id);
        let (Some(view), Some(client)) = (self.views.all.get_mut(&id), self.clients.get(&id.0))
        else {
            return;
        };
        let State::Shows(has) = &mut view.state else {
            return;
        };
        let ending = view.ending;
        let rest = self.registry.around();
        let newest = rest.newest(view.block, view.run, &view.output);
        if let Some(newest) = newest.filter(|newest| newest.version > *has) {
            let has_room = view.pace.as_mut().is_none_or(Pace::has_room);
            // The last one is sent to who does not look too.
            let may = has_room || ending.is_some();
            if !may || is_after || client.out.is_full() || client.out.has_picture() {
                return;
            }
            *has = newest.version;
            view.cuts += 1;
            let whole = Whole {
                cut: view.cuts,
                after: newest.version,
                size: newest.value.size,
                format: &newest.value.format,
                leaves_out: false,
                body: &newest.value.body,
                as_text: false,
            };
            whole.send(client, id.1);
            if let Some(pace) = &mut view.pace {
                pace.sent(view.cuts);
            }
            self.views.took_turn(id);
        }
        if let Some(why) = ending {
            self.end_view(id, why, None);
        }
    }
}
