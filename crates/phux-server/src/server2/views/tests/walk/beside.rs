//! The model in `blood/model/beside.blood`: two views of one client that reads
//! a part at a time. What it gets, and in what order, is held against it.

use super::*;

/// As much of a picture as is written at a time. With four of them waiting,
/// another large one has to wait too.
const PART: usize = BEHIND_BYTES / 4;

struct Beside {
    play: Play,
    /// What the client got at the last step.
    got: String,
}

impl Beside {
    /// One is the model's first view, and two its second.
    fn view(&self, number: u32) -> Got<ViewId> {
        let stream = StreamId::new(number.into()).ok_or("no stream")?;
        Ok((self.play.client.id.0, stream))
    }

    fn last(&self, id: ViewId) -> Option<u64> {
        let last =
            |server: &mut crate::server2::host::Server, _| match server.views.all.get(&id)?.state {
                State::Follows(last) => Some(last),
                State::Waits(_) | State::Behind | State::Shows(_) => None,
            };
        self.play.host.with(last)
    }

    fn picture(&self, number: u32, bytes: usize) -> Tested {
        let id = self.view(number)?;
        let cut = Cut {
            body: vec![0; bytes].into(),
            // A view that is behind does not look at it.
            ..picture(self.last(id).unwrap_or_default(), false)?
        };
        self.play.host.with(|server, _| server.cut(id, &cut, true));
        Ok(())
    }

    /// The creator draws a small one for every view that asks.
    fn draws(&self) -> Tested {
        let heard: Vec<_> = self.play.heard.0.borrow_mut().drain(..).collect();
        for message in heard {
            if let ToCreator::BlockView { request, .. } = message {
                let cut = Cut {
                    body: vec![0].into(),
                    ..picture(self.play.seq, false)?
                };
                self.play.hears(ToCore::Said(FromCreator::BlockCut {
                    request,
                    answer: Answered::Ok(cut),
                }));
            }
        }
        Ok(())
    }

    /// The client takes as much as is written at a time.
    fn reads(&mut self) -> Tested {
        let mut bytes = BytesMut::new();
        self.play.client.written.pull(&mut bytes);
        let count = bytes.len();
        while let Some(frame) = split_frame(&mut bytes)? {
            let frame = frame.freeze();
            let wire::FromServer::Client(message) = wire::FromServer::decode(&frame)? else {
                return Err("that is for creators".into());
            };
            let (what, stream) = match message {
                ToClient::CutBegin(_) => continue,
                ToClient::CutChunk(part) => ('p', part.stream),
                ToClient::CutReady(ready) => ('r', ready.stream),
                ToClient::Output(output) => ('k', output.stream),
                other => return Err(format!("it was sent {other:?}").into()),
            };
            write!(self.got, "{what}{}", stream.get() - 1)?;
        }
        if self.play.client.written.wrote(count) {
            let client = self.play.client.id.0;
            self.play.host.with(|server, _| server.caught_up(client));
        }
        Ok(())
    }
}

impl Real for Beside {
    fn start(&mut self) -> Tested {
        self.play.leaves(self.play.client.id.0);
        self.play.client = self.play.joins()?;
        let views = [self.view(1)?, self.view(2)?];
        for id in views {
            self.play.opens(id)?;
        }
        self.play.host.with(|server, _| {
            if let Some(client) = server.clients.get_mut(&views[0].0) {
                client.chunk = PART;
            }
            for id in views {
                if let Some(view) = server.views.all.get_mut(&id) {
                    view.state = State::Follows(self.play.seq);
                }
            }
        });
        self.play.heard.0.borrow_mut().clear();
        self.got.replace_range(.., "-");
        Ok(())
    }

    async fn act(&mut self, step: &Step) -> Got<bool> {
        self.got.replace_range(.., "-");
        match step.act {
            'L' => self.picture(1, step.at * PART)?,
            'S' if step.at == 1 => self.picture(2, 1)?,
            'S' => self.picture(2, step.at * PART)?,
            'K' => {
                let id = self.view(2)?;
                let seq = self.last(id).ok_or("it does not follow")? + 1;
                let key = Body::default();
                self.play.host.with(|server, _| server.chunk(id, seq, &key));
            }
            'W' => self.reads()?,
            other => return Err(format!("no step is called {other}").into()),
        }
        settle().await;
        self.draws()?;
        settle().await;
        Ok(true)
    }

    fn seen(&mut self) -> Got<String> {
        Ok(self.got.clone())
    }
}

#[tokio::test(start_paused = true)]
async fn a_client_is_sent_two_views_as_the_model_says() -> Tested {
    let mut beside = Beside {
        play: Play::new()?,
        got: String::new(),
    };
    let walk = walk_all(&mut beside, include_str!("../../../beside.graph"));
    LocalSet::new().run_until(walk).await
}
