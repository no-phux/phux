//! Open views, and what is put out in them.

use std::collections::{BTreeMap, VecDeque};
use std::ops::Bound;
use std::time::Duration;

use bytes::Bytes;
use phux_core::block::{BlockKey, RunId};
use phux_protocol::ids::StreamId;
use phux_protocol::input::mouse::MouseButton;
use phux_protocol::v2 as wire;
use phux_protocol::v2::server::{EndWhy, Output, ViewEnd};
use phux_resource::creator::{Body, Cut, CutWhy, Item, OpenView, RunAt, Size, Tag, ViewFailed};

use super::client::BEHIND_BYTES;
use super::host::Server;
use super::sizes::ViewId;
use newest::Whole;
pub(super) use pace::Pace;

mod newest;
mod pace;

/// How long a creator gets to draw a picture.
const DRAWS_WITHIN: Duration = Duration::from_secs(10);

/// How long a picture waits for what it stands for. That is on its way as a
/// rule, but it may be lost, and the picture has to come all the same. An
/// estimate, not measured.
const COMES_WITHIN: Duration = Duration::from_millis(250);

/// Most bytes of what a client sends up that are kept.
pub(super) const UP_BYTES: usize = 4 * 1024;

/// Every open view.
#[derive(Debug, Default)]
pub(super) struct Views {
    pub(super) all: BTreeMap<ViewId, View>,
    /// The buttons that are held in each.
    pub(super) held: BTreeMap<ViewId, Vec<MouseButton>>,
    /// Counts what was asked for, so that a late picture is known as one.
    asked: u64,
    /// Counts the pictures that views were sent, of either sort.
    turns: u64,
}

/// One client watching one output of one run.
#[derive(Debug)]
pub(super) struct View {
    pub(super) block: BlockKey,
    pub(super) run: RunId,
    pub(super) output: Tag,
    pub(super) format: Tag,
    /// What may be sent into it, by position. Empty: it only looks.
    pub(super) input: Vec<Tag>,
    /// It has no say in how large the block is.
    pub(super) looks: bool,
    /// Its size counts only while no other has one, whenever it comes.
    pub(super) gives_way: bool,
    /// How many pictures it had.
    pub(super) cuts: u32,
    pub(super) state: State,
    pub(super) had: Had,
    /// For a client that says when it has shown one.
    pub(super) pace: Option<Pace>,
    /// When it was last sent a picture, by [`Views::turns`].
    pub(super) turn: u64,
    /// Its last picture was drawn and found the line full.
    pub(super) missed: bool,
    /// What its client sent up, until it was sent the picture for that.
    pub(super) up: Option<Body>,
    /// It is over once it has its picture.
    pub(super) ending: Option<EndWhy>,
}

/// What a view's last picture was.
#[derive(Debug, Default)]
pub(super) struct Had {
    size: Option<Size>,
    /// It left something out.
    lacks: bool,
    /// It was asked for by this view when its block had had so many sizes.
    of: Option<u64>,
}

impl Had {
    /// Whether another one shows no more than this, were there no newer output.
    fn is_like(&self, cut: &Cut) -> bool {
        let fills = self.lacks && !cut.leaves_out;
        self.size == cut.size && !fills
    }
}

/// How far a view is.
#[derive(Debug)]
pub(super) enum State {
    /// It waits for a picture, and keeps what comes after it.
    Waits(Held),
    /// It has everything up to this chunk.
    Follows(u64),
    /// Its client reads too slowly. It gets a picture when it caught up.
    Behind,
    /// Its output shows only its newest, and it has this one of them. 0: none
    /// yet.
    Shows(u64),
}

/// What came while a view waited.
#[derive(Debug, Default)]
pub(super) struct Held {
    asked: u64,
    /// How many sizes its block had had by then.
    sizes: u64,
    /// The last chunk its client has, if it was following.
    from: Option<u64>,
    /// Its picture, while a chunk that it stands for is still to come.
    drawn: Option<Cut>,
    chunks: VecDeque<(u64, Body)>,
    bytes: usize,
    /// The newest chunk that was not kept. A picture without it won't do.
    lost: u64,
}

impl Held {
    fn keep(&mut self, seq: u64, body: Body) {
        self.bytes += body.len();
        self.chunks.push_back((seq, body));
        if self.bytes > BEHIND_BYTES {
            self.lost = seq;
            self.chunks.clear();
            self.bytes = 0;
        }
    }

    /// Whether a picture came before a chunk that it stands for, which a
    /// client that was following has to get.
    fn is_early(&self, after: u64) -> bool {
        let last = self.chunks.back().map_or(self.lost, |(seq, _)| *seq);
        self.from.is_some_and(|from| after > from.max(last))
    }

    /// What a client that was following still has to get before a picture: a
    /// copy is in what a program says, never in a picture. One that missed
    /// something gets only the picture.
    fn before(&mut self, after: u64) -> Vec<(u64, Body)> {
        let mut next = self.from.map(|from| from + 1);
        let mut before = Vec::new();
        while let Some((seq, body)) = self.chunks.pop_front_if(|(seq, _)| *seq <= after) {
            if Some(seq) == next {
                next = Some(seq + 1);
                before.push((seq, body));
            }
        }
        before
    }
}

const fn of(client: u32) -> (Bound<ViewId>, Bound<ViewId>) {
    let Some(first) = StreamId::new(1) else {
        return (Bound::Unbounded, Bound::Unbounded);
    };
    let end = match client.checked_add(1) {
        Some(next) => Bound::Excluded((next, first)),
        None => Bound::Unbounded,
    };
    (Bound::Included((client, first)), end)
}

impl Views {
    pub(super) fn of_client(&self, client: u32) -> Vec<ViewId> {
        self.all.range(of(client)).map(|(id, _)| *id).collect()
    }

    fn of_block(&self, block: BlockKey, run: Option<RunId>) -> Vec<ViewId> {
        let all = self.all.iter();
        let own =
            all.filter(|(_, view)| view.block == block && run.is_none_or(|run| run == view.run));
        own.map(|(id, _)| *id).collect()
    }

    /// Whether another view of its client had none for longer, missed its last
    /// one and has the next drawn. What always has a new one would else fill the
    /// line each time before that is there. Only for whom a creator did draw:
    /// one that hangs holds up nobody else, and one that hangs later does so for
    /// [`DRAWS_WITHIN`] at most.
    pub(super) fn is_after(&self, id: ViewId) -> bool {
        let Some(own) = self.all.get(&id) else {
            return false;
        };
        let mut others = self.all.range(of(id.0));
        others.any(|(_, view)| {
            view.missed && view.turn < own.turn && matches!(view.state, State::Waits(_))
        })
    }

    pub(super) fn took_turn(&mut self, id: ViewId) {
        self.turns += 1;
        if let Some(view) = self.all.get_mut(&id) {
            view.turn = self.turns;
            view.missed = false;
        }
    }
}

impl Server {
    pub(super) fn add_view(&mut self, id: ViewId, view: View) {
        if let Some(client) = self.clients.get(&id.0) {
            client.out.shows(id.1, view.block);
        }
        self.views.all.insert(id, view);
    }

    /// Something came out of a run, for everyone who watches it.
    pub(super) fn put_out(&mut self, at: RunAt, output: &Tag, item: &Item) {
        for id in self.views.of_block(at.block, Some(at.run)) {
            if self
                .views
                .all
                .get(&id)
                .is_none_or(|view| view.output != *output)
            {
                continue;
            }
            match item {
                Item::Chunk { seq, body } => self.chunk(id, *seq, body),
                // It was drawn at this size when it was opened.
                Item::Cut { why, cut }
                    if *why == CutWhy::Resized && self.is_sized(id) && self.has_all(id, cut) => {}
                // It would show nothing new, and leave out what they read back in.
                Item::Cut { why, cut } if *why == CutWhy::Final && self.has_all(id, cut) => {}
                Item::Cut { cut, .. } => self.cut(id, cut, false),
                Item::Record(_) | Item::Snapshot(_) => {}
            }
        }
        if let Item::Cut { why, .. } = item
            && *why == CutWhy::Resized
        {
            self.sizes.drawn(at.block);
        }
    }

    /// Whether its picture was asked for after the size that is drawn now.
    fn is_sized(&self, id: ViewId) -> bool {
        let view = self.views.all.get(&id);
        view.is_some_and(|view| {
            let due = self.sizes.due(view.block);
            due.is_some() && view.had.of == due
        })
    }

    fn has_all(&self, id: ViewId, cut: &Cut) -> bool {
        let view = self.views.all.get(&id);
        view.is_some_and(|view| {
            view.had.is_like(cut) && matches!(view.state, State::Follows(last) if last >= cut.after)
        })
    }

    fn chunk(&mut self, id: ViewId, seq: u64, body: &Body) {
        let (Some(view), Some(client)) = (self.views.all.get_mut(&id), self.clients.get(&id.0))
        else {
            return;
        };
        match &mut view.state {
            State::Behind | State::Shows(_) => {}
            State::Waits(held) => {
                held.keep(seq, body.clone());
                if let Some(cut) = held.drawn.take_if(|cut| cut.after <= seq) {
                    self.cut(id, &cut, true);
                }
            }
            State::Follows(last) if seq <= *last => {}
            State::Follows(_) if client.out.is_behind(id.1) => view.state = State::Behind,
            State::Follows(last) if seq == *last + 1 && body.len() <= client.chunk => {
                *last = seq;
                client.out.say(Output {
                    stream: id.1,
                    cut: view.cuts,
                    seq,
                    bytes: wire::Data(Bytes::clone(body)),
                });
            }
            // A gap, or more in one piece than the client takes.
            State::Follows(_) => {
                self.draw(id);
                // It waits now, and the picture may have this one too.
                self.chunk(id, seq, body);
            }
        }
    }

    /// Start a view over from a picture. One that is `own` was drawn for what
    /// its client sent up, if it did.
    fn cut(&mut self, id: ViewId, cut: &Cut, own: bool) {
        let (Some(view), Some(client)) = (self.views.all.get_mut(&id), self.clients.get(&id.0))
        else {
            return;
        };
        if cut.format != view.format {
            return self.draw(id);
        }
        // One this small goes before the large ones, as text does. Waiting for
        // them, its view would show no key until they are through.
        let is_small = cut.body.len() <= client.chunk;
        let waits = if is_small {
            client.out.is_behind(id.1)
        } else {
            client.out.is_full()
        };
        if waits || matches!(view.state, State::Behind) {
            view.missed = true;
            view.state = State::Behind;
            return;
        }
        let stream = id.1;
        let mut of = None;
        let chunks = match &mut view.state {
            State::Waits(held) if held.lost > cut.after => return self.draw(id),
            State::Waits(held) => {
                for (seq, body) in held.before(cut.after) {
                    if body.len() > client.chunk {
                        break;
                    }
                    client.out.say(Output {
                        stream,
                        cut: view.cuts,
                        seq,
                        bytes: wire::Data(Bytes::clone(&body)),
                    });
                }
                of = own.then_some(held.sizes);
                std::mem::take(&mut held.chunks)
            }
            State::Follows(_) | State::Behind | State::Shows(_) => VecDeque::new(),
        };
        view.cuts += 1;
        view.state = State::Follows(cut.after);
        view.had = Had {
            size: cut.size,
            lacks: cut.leaves_out,
            of,
        };
        if own {
            view.up = None;
        }
        let whole = Whole {
            cut: view.cuts,
            after: cut.after,
            size: cut.size,
            format: &view.format,
            leaves_out: cut.leaves_out,
            body: &cut.body,
            as_text: is_small,
        };
        whole.send(client, stream);
        self.views.took_turn(id);
        for (seq, body) in chunks {
            self.chunk(id, seq, &body);
        }
        if self.is_owed(id) {
            self.draw(id);
        } else {
            self.end_if_done(id);
        }
    }

    /// Whether it follows, and its client still waits for a picture of its own.
    fn is_owed(&self, id: ViewId) -> bool {
        let view = self.views.all.get(&id);
        view.is_some_and(|view| view.up.is_some() && matches!(view.state, State::Follows(_)))
    }

    /// Begin a view: with the newest there is, or with a picture.
    pub(super) fn begin(&mut self, id: ViewId) {
        let view = self.views.all.get(&id);
        if view.is_some_and(|view| matches!(view.state, State::Shows(_))) {
            self.renew(id);
        } else {
            self.draw(id);
        }
    }

    /// Ask for a picture for a view, which waits for it.
    fn draw(&mut self, id: ViewId) {
        let Some(view) = self.views.all.get_mut(&id) else {
            return;
        };
        self.views.asked += 1;
        let asked = self.views.asked;
        let mut held = match std::mem::replace(&mut view.state, State::Behind) {
            State::Waits(held) => held,
            State::Follows(last) => Held {
                from: Some(last),
                ..Held::default()
            },
            State::Behind | State::Shows(_) => Held::default(),
        };
        held.asked = asked;
        held.sizes = self.sizes.count(view.block);
        held.drawn = None;
        view.state = State::Waits(held);
        let open = OpenView {
            output: view.output.clone(),
            formats: vec![view.format.clone()],
            size: None,
            up: view.up.clone(),
        };
        let (Ok(waiting), Some(host)) = (self.registry.view(view.block, open), self.host()) else {
            return self.end_view(id, EndWhy::CreatorAway, None);
        };
        tokio::task::spawn_local(async move {
            let drawn = tokio::time::timeout(DRAWS_WITHIN, waiting).await;
            let drawn = drawn.ok().and_then(Result::ok);
            host.with(|server, _| server.drawn(id, asked, drawn));
        });
    }

    /// Something for whoever serves a view. It is asked for a new picture
    /// with that in hand.
    pub(super) fn view_up(&mut self, id: ViewId, up: Bytes) {
        // It crossed the end of the view, or nobody would read so much.
        let Some(view) = self.views.all.get_mut(&id) else {
            return;
        };
        let is_drawn = !matches!(view.state, State::Shows(_));
        if up.len() > UP_BYTES || !is_drawn {
            return;
        }
        view.up = Some(up.into());
        // One that is behind gets its picture once it has caught up.
        if !matches!(view.state, State::Behind) {
            self.draw(id);
        }
    }

    fn drawn(&mut self, id: ViewId, asked: u64, drawn: Option<Result<Cut, ViewFailed>>) {
        let view = self.views.all.get(&id);
        let waits = view
            .is_some_and(|view| matches!(&view.state, State::Waits(held) if held.asked == asked));
        if !waits {
            // Everyone got a picture meanwhile.
            return;
        }
        match drawn {
            Some(Ok(cut)) => {
                if let Some(view) = self.views.all.get_mut(&id)
                    && let State::Waits(held) = &mut view.state
                    && view.ending.is_none()
                    && held.is_early(cut.after)
                {
                    held.drawn = Some(cut);
                    return self.wait_no_longer(id, asked);
                }
                self.cut(id, &cut, true);
            }
            Some(Err(why)) => {
                let over = view.and_then(|view| view.ending);
                let why_over = over.unwrap_or(EndWhy::CreatorAway);
                self.end_view(id, why_over, Some(why.to_string()));
            }
            None => self.end_view(id, EndWhy::CreatorAway, Some("it was not drawn".into())),
        }
    }

    /// Send a picture that waits for a chunk soon, whether that comes or not.
    fn wait_no_longer(&self, id: ViewId, asked: u64) {
        let Some(host) = self.host() else {
            return;
        };
        tokio::task::spawn_local(async move {
            tokio::time::sleep(COMES_WITHIN).await;
            host.with(|server, _| {
                let drawn = server.views.all.get_mut(&id).and_then(|view| {
                    let State::Waits(held) = &mut view.state else {
                        return None;
                    };
                    held.drawn.take_if(|_| held.asked == asked)
                });
                if let Some(cut) = drawn {
                    tracing::warn!(
                        after = cut.after,
                        "a picture came without all it stands for"
                    );
                    server.cut(id, &cut, true);
                }
            });
        });
    }

    /// A client has read what waited, so its views can go on. The one that
    /// waited longest is first, for only one gets a picture now.
    pub(super) fn caught_up(&mut self, client: u32) {
        let mut waiting = self.views.of_client(client);
        waiting.sort_by_key(|id| self.views.all.get(id).map(|view| view.turn));
        for id in waiting {
            let view = self.views.all.get(&id);
            if view.is_some_and(|view| matches!(view.state, State::Behind | State::Shows(_))) {
                self.begin(id);
            }
        }
    }

    /// The runs these views show are over. One that still waits for its last
    /// picture gets it first.
    pub(super) fn end_views(&mut self, block: BlockKey, run: Option<RunId>, why: EndWhy) {
        for id in self.views.of_block(block, run) {
            let Some(view) = self.views.all.get_mut(&id) else {
                continue;
            };
            view.ending = Some(why);
            let drawn = match &mut view.state {
                State::Waits(held) => held.drawn.take(),
                State::Follows(_) | State::Behind | State::Shows(_) => None,
            };
            if let Some(cut) = drawn {
                // Nothing more comes before it.
                self.cut(id, &cut, true);
            }
            if why == EndWhy::RunEnded {
                self.renew(id);
                self.end_if_done(id);
            } else {
                self.end_view(id, why, None);
            }
        }
    }

    fn end_if_done(&mut self, id: ViewId) {
        let view = self.views.all.get(&id);
        let done = view.filter(|view| matches!(view.state, State::Follows(_)));
        if let Some(why) = done.and_then(|view| view.ending) {
            self.end_view(id, why, None);
        }
    }

    pub(super) fn end_view(&mut self, id: ViewId, why: EndWhy, message: Option<String>) {
        let Some(view) = self.views.all.remove(&id) else {
            return;
        };
        self.lets_go(id, view.block);
        self.looks(&view, false);
        if let Some(client) = self.clients.get(&id.0) {
            client.out.say(ViewEnd {
                stream: id.1,
                why,
                last: match view.state {
                    State::Follows(last) | State::Shows(last) => Some(last),
                    State::Waits(_) | State::Behind => None,
                },
                message,
            });
        }
        self.unsized_by(view.block, id);
    }
}

#[cfg(test)]
pub(super) mod tests;
