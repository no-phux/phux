//! What a block shows, for a verb that only looks: one output of a block of any kind, or a whole session.

use bytes::Bytes;
use phux_client::blocks::{Link, LinkError, same};
use phux_protocol::ids::StreamId;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::ViewOpen;
use phux_protocol::v2::server::{EndWhy, ToClient};

use super::film::Film;
use super::{Refusal, Server};

/// All of what an output shows at one time. The format says what the bytes
/// are.
#[derive(Debug)]
pub(super) struct Picture {
    pub(super) format: String,
    pub(super) size: Option<wire::Size>,
    /// The number of the last output that is in it.
    pub(super) after: u64,
    pub(super) bytes: Vec<u8>,
}

/// What came in a view.
#[derive(Debug)]
pub(super) enum Seen {
    /// Forget what was there before: this is all of it.
    Picture(Picture),
    /// It goes on from there with this.
    Output(Bytes),
    Ended(EndWhy),
}

/// The picture that output goes on from.
#[derive(Debug)]
struct Shown {
    cut: u32,
    size: Option<wire::Size>,
    /// The number of the last output that came.
    after: u64,
}

/// A view that only looks: it has no say in the size, and can't type.
#[derive(Debug)]
pub(super) struct View {
    stream: StreamId,
    /// A picture that is not all here, and its number.
    coming: Option<(u32, Picture)>,
    shown: Option<Shown>,
}

impl View {
    pub(super) async fn next(&mut self, link: &mut Link) -> Result<Seen, LinkError> {
        loop {
            if let Some(seen) = self.take(link.next().await?) {
                return Ok(seen);
            }
        }
    }

    fn take(&mut self, message: ToClient) -> Option<Seen> {
        match message {
            ToClient::CutBegin(cut) if cut.stream == self.stream => {
                let picture = Picture {
                    format: cut.format.as_str().to_owned(),
                    size: cut.size,
                    after: cut.after,
                    bytes: Vec::new(),
                };
                self.coming = Some((cut.cut, picture));
            }
            ToClient::CutChunk(part) if part.stream == self.stream => {
                let coming = self.coming.as_mut().filter(|(cut, _)| *cut == part.cut);
                if let Some((_, picture)) = coming {
                    picture.bytes.extend_from_slice(&part.bytes.0);
                }
            }
            ToClient::CutReady(ready) if ready.stream == self.stream => {
                let (cut, picture) = self.coming.take_if(|(cut, _)| *cut == ready.cut)?;
                let now = Shown {
                    cut,
                    size: picture.size.clone(),
                    after: picture.after,
                };
                // The end of a run brings one more, of what was all seen.
                let is_new = self.shown.replace(now).is_none_or(|before| {
                    before.after != picture.after || before.size != picture.size
                });
                return is_new.then_some(Seen::Picture(picture));
            }
            // What goes on from another picture is out of date.
            ToClient::Output(output) if output.stream == self.stream => {
                let shown = self.shown.as_mut();
                shown.filter(|shown| shown.cut == output.cut)?.after = output.seq;
                return Some(Seen::Output(output.bytes.0));
            }
            ToClient::ViewEnd(end) if end.stream == self.stream => {
                return Some(Seen::Ended(end.why));
            }
            _ => {}
        }
        None
    }
}

impl Server {
    /// Look at one output of a block, in whichever of these formats it likes
    /// best.
    pub(super) async fn look(
        &mut self,
        of: &wire::Match,
        output: &str,
        formats: Vec<String>,
    ) -> Result<View, Refusal> {
        let request_id = self.link.number();
        let open = ViewOpen {
            request_id,
            caller: None,
            block: of.block,
            output: output.to_owned(),
            formats,
            size: None,
            after_log: None,
            after_run: None,
            after: None,
            only_looks: Some(true),
            up: None,
            answers: None,
            scale: None,
            gives_way: None,
            asked_by: None,
        };
        self.link.send(open).await?;
        let opened = self.link.answer(request_id, |message| match message {
            ToClient::ViewOpened(view) if view.request_id == request_id => Some(view.stream),
            _ => None,
        });
        Ok(View {
            stream: opened.await?,
            coming: None,
            shown: None,
        })
    }

    /// A whole session, on a screen of this size.
    pub(super) async fn film(
        mut self,
        target: Option<&str>,
        size: (u16, u16),
    ) -> Result<Film, Refusal> {
        let (session, at) = self.session_or_shown(target).await?;
        let session = same(&session).map_err(LinkError::from)?;
        let at = at.map(|at| same(&at.block)).transpose();
        let at = at.map_err(LinkError::from)?;
        Film::open(self.link, session, at, size).await
    }
}
