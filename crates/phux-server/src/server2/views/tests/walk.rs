//! Every step of the model in `blood/model/views.blood`, done to a server with
//! a creator that shows something else than a terminal. The model says what is
//! sent and in what order. Next to its client is one that never reads, and
//! that changes nothing.

use std::cell::RefCell;
use std::fmt::Write as _;
use std::rc::Rc;

use phux_core::block::CreatorName;
use phux_resource::creator::{
    Announced, Answered, CutWhy, FromCreator, Report, Reported, ToCore, ToCreator,
};
use serde_json::json;

use super::*;
use crate::creators::{ConnId, NotReading, Peer};
use crate::model_walk::{Real, Step, walk_all};
use crate::server2::client::Client;

mod beside;
mod last;
mod older;

type Got<T> = Result<T, Box<dyn std::error::Error>>;

/// Two of these are more than may wait, and one is not.
const CHANGE: usize = BEHIND_BYTES * 2 / 3;
const PICTURE: usize = 2 * BEHIND_BYTES;

/// What the creator was asked and told.
#[derive(Debug, Default, Clone)]
struct Heard(Rc<RefCell<Vec<ToCreator>>>);

impl Peer for Heard {
    fn say(&self, message: ToCreator) -> Result<(), NotReading> {
        self.0.borrow_mut().push(message);
        Ok(())
    }
}

/// A creator with one block, and two clients that watch it.
struct Play {
    host: Host,
    creator: ConnId,
    heard: Heard,
    at: RunAt,
    /// The last change that came, now and when this walk began.
    seq: u64,
    /// The last that the creator drew. It may be ahead.
    drew: u64,
    began: u64,
    clients: u32,
    client: Watching,
    slow: Watching,
    _dir: tempfile::TempDir,
}

/// A client's view, and what was sent to it that it did not read.
struct Watching {
    id: ViewId,
    written: Written,
    bytes: usize,
    sent: Vec<ToClient>,
    /// A picture that was asked for and did not come, with the last change in it.
    drawn: Option<u64>,
}

impl Watching {
    fn new(client: u32, written: Written) -> Got<Self> {
        Ok(Self {
            id: (client, StreamId::new(1).ok_or("no stream")?),
            written,
            bytes: 0,
            sent: Vec::new(),
            drawn: None,
        })
    }
}

fn declaration() -> serde_json::Value {
    let facts = json!({
        "placeable": true, "needs_binding": false, "can_be_bound_to": false,
        "can_run_again": false, "controllable": false, "ends_with": "itself",
        "holds_server": false, "converses": false,
    });
    let screen = json!({
        "name": "screen", "delivery": "stream", "formats": ["test.frames/1"],
        "watch": {"verbs": ["observe"]},
    });
    json!({
        "name": "test.feed", "version": "1", "contract": 1,
        "flavors": [{
            "name": "feed", "title": "Feed", "options_format": "test.none/1",
            "outputs": [screen], "facts": facts,
            "events": [{"name": "moved", "need": {"verbs": ["observe"]}}],
        }],
    })
}

/// One for everybody leaves something out, and one that a client wants does not.
fn picture(after: u64, own: bool) -> Got<Cut> {
    Ok(Cut {
        format: Tag::new("test.frames/1")?,
        size: None,
        after,
        leaves_out: !own,
        body: vec![0; PICTURE].into(),
    })
}

/// Everything that is on its way arrives. The clock stands still otherwise.
async fn settle() {
    for _ in 0..4 {
        tokio::task::yield_now().await;
    }
}

impl Play {
    fn new() -> Got<Self> {
        let (dir, host) = a_host()?;
        let heard = Heard::default();
        let name: CreatorName = "test.feed".parse().map_err(|_| "no name")?;
        let creator = host.with(|server, _| {
            let peer = Box::new(heard.clone());
            server.registry.connect(&name, peer)
        });
        let mut play = Self {
            host,
            creator,
            heard,
            at: AT,
            seq: 0,
            drew: 0,
            began: 0,
            clients: 2,
            client: Watching::new(1, Out::new().1)?,
            slow: Watching::new(2, Out::new().1)?,
            _dir: dir,
        };
        play.says(json!({"type": "creator_register", "declaration": declaration()}))?;
        let ready = play.heard.0.borrow_mut().drain(..).find_map(|message| {
            let ToCreator::CreatorReady(ready) = message else {
                return None;
            };
            Some(ready.generation)
        });
        play.at.generation = ready.ok_or("the creator was refused")?;
        play.says(json!({
            "type": "block_announce", "generation": play.at.generation,
            "announce": {"external": "camera", "flavor": "feed"},
        }))?;
        let block = play.heard.0.borrow_mut().drain(..).find_map(|message| {
            let ToCreator::BlockAnnounced { answer, .. } = message else {
                return None;
            };
            Some(answer)
        });
        let Some(Answered::Ok(Announced::New { block, run })) = block else {
            return Err(format!("the block was refused: {block:?}").into());
        };
        (play.at.block, play.at.run) = (block.block, run);
        Ok(play)
    }

    fn hears(&self, message: ToCore) {
        let creator = self.creator;
        self.host
            .with(|server, now| server.registry.hear(creator, message, 0, now));
    }

    fn says(&self, message: serde_json::Value) -> Tested {
        let said: FromCreator = serde_json::from_value(message)?;
        self.hears(ToCore::Said(said));
        Ok(())
    }

    fn shows(&self, item: Item) -> Tested {
        self.hears(ToCore::Reported(Reported {
            at: self.at,
            report: Report::BlockOutput {
                output: Tag::new("screen")?,
                item,
            },
        }));
        Ok(())
    }

    fn change(&mut self) -> Tested {
        self.seq += 1;
        let body = vec![0; CHANGE].into();
        self.shows(Item::Chunk {
            seq: self.seq,
            body,
        })
    }

    /// Give a client a view that has nothing yet.
    fn joins(&mut self) -> Got<Watching> {
        let (out, written) = Out::new();
        self.clients += 1;
        let watching = Watching::new(self.clients, written)?;
        let client = Client {
            chunk: CHANGE,
            ..a_client(self.clients, out)
        };
        self.host.with(|server, _| {
            server.clients.insert(client.id, client);
        });
        Ok(watching)
    }

    fn opens(&self, id: ViewId) -> Tested {
        let view = View {
            block: self.at.block,
            run: self.at.run,
            output: Tag::new("screen")?,
            format: Tag::new("test.frames/1")?,
            input: Vec::new(),
            looks: false,
            gives_way: false,
            cuts: 0,
            state: State::Behind,
            pace: None,
            turn: 0,
            size: None,
            lacks: false,
            missed: false,
            up: None,
            ending: None,
        };
        self.host.with(|server, _| {
            server.views.all.insert(id, view);
            server.draw(id);
        });
        Ok(())
    }

    /// The creator's answer to the newest request for a picture.
    fn arrives(&self, after: u64) -> Tested {
        let asked = self.heard.0.borrow_mut().drain(..).rev().find_map(|one| {
            let ToCreator::BlockView { request, view, .. } = one else {
                return None;
            };
            Some((request, view.up.is_some()))
        });
        let (request, own) = asked.ok_or("nobody asked for a picture")?;
        self.hears(ToCore::Said(FromCreator::BlockCut {
            request,
            answer: Answered::Ok(picture(after, own)?),
        }));
        Ok(())
    }
}

impl Play {
    fn leaves(&self, client: u32) {
        self.host.with(|server, _| {
            server.clients.remove(&client);
            for id in server.views.of_client(client) {
                server.end_view(id, EndWhy::Asked, None);
            }
        });
    }
}

impl Real for Play {
    fn start(&mut self) -> Tested {
        self.leaves(self.client.id.0);
        self.leaves(self.slow.id.0);
        self.slow = self.joins()?;
        self.opens(self.slow.id)?;
        self.arrives(self.seq)?;
        self.client = self.joins()?;
        (self.began, self.drew) = (self.seq, self.seq);
        Ok(())
    }

    async fn act(&mut self, step: &Step) -> Got<bool> {
        let id = self.client.id;
        match step.act {
            'O' => self.opens(id)?,
            'U' => self
                .host
                .with(|server, _| server.view_up(id, Bytes::from_static(b"other colors"))),
            'C' => self.change()?,
            'W' => self.shows(Item::Cut {
                why: CutWhy::Resized,
                cut: picture(self.seq, false)?,
            })?,
            'D' => self.client.drawn = Some(self.drew.max(self.seq)),
            'A' => {
                self.drew = self.seq + 1;
                self.client.drawn = Some(self.drew);
            }
            'P' => {
                let after = self.client.drawn.take().ok_or("nothing was drawn")?;
                self.arrives(after)?;
            }
            'R' => {
                self.client.sent.clear();
                let bytes = std::mem::take(&mut self.client.bytes);
                if self.client.written.wrote(bytes) {
                    self.host.with(|server, _| server.caught_up(id.0));
                }
            }
            'T' => tokio::time::advance(COMES_WITHIN).await,
            other => return Err(format!("no step is called {other}").into()),
        }
        settle().await;
        Ok(true)
    }

    fn seen(&mut self) -> Got<String> {
        let client = &mut self.client;
        let mut bytes = BytesMut::new();
        while client.written.pull(&mut bytes) {}
        client.bytes += bytes.len();
        while let Some(frame) = split_frame(&mut bytes)? {
            let frame = frame.freeze();
            let wire::FromServer::Client(message) = wire::FromServer::decode(&frame)? else {
                return Err("that is for creators".into());
            };
            client.sent.push(message);
        }
        let state = self.host.with(|server, _| {
            let view = server.views.all.get(&client.id);
            view.map_or_else(
                || "closed".to_owned(),
                |view| match &view.state {
                    State::Waits(held) if held.drawn.is_some() => "early".to_owned(),
                    State::Waits(_) => "waits".to_owned(),
                    State::Follows(last) => (last - self.began).to_string(),
                    State::Behind => "behind".to_owned(),
                    State::Shows(_) => "shows".to_owned(),
                } + if view.up.is_some() { "?" } else { "" },
            )
        });
        let mut out = state;
        let mut picture = 0;
        for message in &client.sent {
            match message {
                ToClient::Output(change) => write!(out, ",{}", change.seq - self.began)?,
                ToClient::CutBegin(cut) => {
                    let which = if cut.leaves_out.is_none() { 'o' } else { 'p' };
                    write!(out, ",{which}{}", cut.after - self.began)?;
                }
                ToClient::CutChunk(part) => picture += part.bytes.0.len(),
                ToClient::CutReady(_) => assert_eq!(std::mem::take(&mut picture), PICTURE),
                other => return Err(format!("it was sent {other:?}").into()),
            }
        }
        Ok(out)
    }
}

#[tokio::test(start_paused = true)]
async fn a_client_is_sent_what_the_model_says() -> Tested {
    let mut play = Play::new()?;
    let walk = walk_all(&mut play, include_str!("../../views.graph"));
    LocalSet::new().run_until(walk).await
}
