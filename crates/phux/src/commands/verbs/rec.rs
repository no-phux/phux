//! `phux rec`: what a block that writes for a terminal shows, or a whole session in
//! one picture. Whoever records only looks, so no size changes for it.

use std::time::Duration;

use bytes::Bytes;
use phux_client::blocks::{LinkError, same};
use phux_client::deadline::Deadline;
use phux_client::record::{HeadlessRecording, Tape};
use phux_client_core::blocks::LeftWhy;
use phux_core::block::{BlockKey, Outcome};
use phux_protocol::v2 as wire;
use phux_protocol::v2::server::EndWhy;
use phux_protocol::v2::terminal::{SCREEN, VT, screen_of};
use phux_record::{Cells, MarkInbox, cells_for_pixels, parse_pixel_size};
use tokio::time::{Instant, MissedTickBehavior, interval};

use super::film::Film;
use super::view::{Seen, View};
use super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Server, codes};
use crate::commands::RecArgs;
use crate::commands::rec::{self, Counter, Plan};
use crate::output::quoted;

/// How often a recording looks for marks.
const MARKS: Duration = Duration::from_millis(100);

/// How long the records may take to say how a run ended.
const TOLD_WITHIN: Duration = Duration::from_secs(2);

pub(super) async fn run(server: Server, args: RecArgs) -> Done {
    let json = server.json;
    let Some(out) = args.out.clone() else {
        return Ok(rec::missing_out(json));
    };
    let asked = rec::asked(&args, &out);
    // What is wrong with the flags is said before anything is recorded.
    let plan = match Plan::of(&asked) {
        Ok(plan) => plan,
        Err(said) => return Ok(said),
    };
    let target = args.target.as_deref();
    let source = if args.composited {
        let size = cells_of(args.size.as_deref())?;
        let film = server.film(target, size).await?;
        Source::Session {
            film: Box::new(film),
            size: Some(size),
        }
    } else {
        server.source(target).await?
    };
    let recorded = tape(
        source,
        asked.duration.map(Duration::from_secs),
        Counter::new(json),
    )
    .await?;
    let (header, events) = rec::into_timeline(recorded, plan.idle_limit)
        .map_err(|why| Refusal::new(codes::CLI_ERROR, why, "", EXIT_FAILURE))?;
    Ok(plan.finish(&asked, header, events))
}

/// What is recorded.
enum Source {
    Block {
        server: Box<Server>,
        view: Box<View>,
        block: BlockKey,
    },
    Session {
        film: Box<Film>,
        /// Until its first frame.
        size: Option<Cells>,
    },
}

enum Heard {
    /// The screen from here on, and how large it is.
    Picture(Cells, Vec<u8>),
    Output(Bytes),
    /// It ended or was closed, with this status if it is known.
    Ended(Option<i32>),
    /// There is no more to come.
    Over,
}

impl Source {
    async fn next(&mut self) -> Result<Heard, Refusal> {
        match self {
            Self::Block {
                server,
                view,
                block,
            } => match view.next(&mut server.link).await {
                Ok(Seen::Picture(picture)) => {
                    let size = picture.size.as_ref().and_then(cells).unwrap_or_default();
                    Ok(Heard::Picture(size, screen_of(&picture.bytes).to_vec()))
                }
                Ok(Seen::Output(bytes)) => Ok(Heard::Output(bytes)),
                Ok(Seen::Ended(EndWhy::RunEnded | EndWhy::BlockGone)) => {
                    Ok(Heard::Ended(server.status(*block).await))
                }
                Ok(Seen::Ended(_)) => Ok(Heard::Over),
                // What is recorded so far is worth keeping.
                Err(why) if why.is_lost() => Ok(Heard::Over),
                Err(why) => Err(why.into()),
            },
            Self::Session { film, size } => {
                let frame = film.next().await?;
                Ok(match (frame, size.take()) {
                    (Some(frame), Some(size)) => Heard::Picture(size, frame),
                    (Some(frame), None) => Heard::Output(frame.into()),
                    (None, _) => Heard::Over,
                })
            }
        }
    }
}

/// The grid for `--size`, in pixels of the face a recording is drawn with.
fn cells_of(size: Option<&str>) -> Result<Cells, Refusal> {
    let Some(text) = size else {
        return Ok(cells_for_pixels(1920, 1080));
    };
    let (width, height) = parse_pixel_size(text).ok_or_else(|| {
        let message = format!("--size {} is not WIDTHxHEIGHT pixels", quoted(text));
        let remedy = "pass a size such as 1920x1080; both numbers must be greater than 0";
        Refusal::new(codes::IO, message, remedy, EXIT_USAGE)
    })?;
    Ok(cells_for_pixels(width, height))
}

fn cells(size: &wire::Size) -> Option<Cells> {
    Some((size.width.try_into().ok()?, size.height.try_into().ok()?))
}

/// Record until it is over, this long, or Ctrl-C. It starts with the first
/// picture.
async fn tape(
    mut source: Source,
    limit: Option<Duration>,
    mut counter: Counter,
) -> Result<HeadlessRecording, Refusal> {
    let interrupt = tokio::signal::ctrl_c();
    tokio::pin!(interrupt);
    let mut tape = Tape::starts_now();
    let first = tokio::select! {
        _ = &mut interrupt => return Ok(tape.finish()),
        heard = source.next() => heard?,
    };
    let started = Instant::now();
    let deadline = async {
        match limit {
            Some(limit) => tokio::time::sleep_until(started + limit).await,
            None => std::future::pending().await,
        }
    };
    tokio::pin!(deadline);
    let mut looks = interval(MARKS);
    looks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut is_over = hear(&mut tape, first, Duration::ZERO);
    // Without an inbox there are no marks.
    let mut marks = MarkInbox::register().ok();
    while !is_over {
        // It goes on where it was while marks are looked for.
        let next = source.next();
        tokio::pin!(next);
        let heard = loop {
            tokio::select! {
                biased;
                () = &mut deadline => break Heard::Over,
                _ = &mut interrupt => break Heard::Over,
                _ = looks.tick() => {
                    tape.take_marks(&mut marks, started.elapsed());
                    counter.show(started.elapsed(), format_args!("{} events", tape.events()));
                }
                heard = &mut next => break heard?,
            }
        };
        is_over = hear(&mut tape, heard, started.elapsed());
    }
    counter.done();
    tape.take_marks(&mut marks, started.elapsed());
    Ok(tape.finish())
}

/// Whether that was the last of it.
fn hear(tape: &mut Tape, heard: Heard, at: Duration) -> bool {
    match heard {
        Heard::Picture((cols, rows), bytes) => tape.snapshot(cols, rows, &bytes, at),
        Heard::Output(bytes) => tape.output(&bytes, at),
        Heard::Ended(status) => {
            tape.exit(status, at);
            return true;
        }
        Heard::Over => return true,
    }
    false
}

impl Server {
    /// The output that a block writes for a terminal, whatever made it. `None`:
    /// it has none.
    pub(super) async fn writes(&mut self, of: &wire::Match) -> Result<Option<String>, Refusal> {
        let Some(flavor) = self.declared(of).await? else {
            return Ok(Some(SCREEN.to_owned()));
        };
        let mut outputs = flavor.outputs.iter();
        let output = outputs.find(|output| output.formats.iter().any(|format| format == VT));
        Ok(output.map(|output| output.name.clone()))
    }

    /// A view of a block that writes for a terminal, whatever made it.
    async fn source(mut self, target: Option<&str>) -> Result<Source, Refusal> {
        let found = self.block_to_read(target).await?;
        let output = self.writes(&found).await?.ok_or_else(|| {
            let (at, kind) = (found.alias.0, &found.made_by.flavor);
            let message = format!("@{at} is a {kind}, and a recording is of what a terminal shows");
            let remedy = "read what it shows now with `phux snapshot --out FILE`";
            Refusal::new(codes::WRONG_RESOURCE_KIND, message, remedy, EXIT_USAGE)
        })?;
        // The records say how it ends.
        let session = same(&found.session).map_err(LinkError::from)?;
        self.link.watch(session).await?;
        let view = self.look(&found, &output, vec![VT.to_owned()]).await?;
        Ok(Source::Block {
            block: same(&found.block.block).map_err(LinkError::from)?,
            server: Box::new(self),
            view: Box::new(view),
        })
    }

    /// The status of a run that just ended, if it had one and the records say
    /// so soon.
    pub(super) async fn status(&mut self, block: BlockKey) -> Option<i32> {
        let deadline = Deadline::new(Some(TOLD_WITHIN));
        loop {
            if let Some(outcome) = self.ended(block) {
                return match outcome {
                    Outcome::Exited { code } => Some(code),
                    _ => None,
                };
            }
            deadline.run(self.link.next()).await?.ok()?;
        }
    }

    /// How a block's run ended, once the records say that it did.
    pub(super) fn ended(&self, block: BlockKey) -> Option<Outcome> {
        let view = self.link.mirror().view()?;
        let outcome = match view.block(block) {
            Some(block) => {
                let run = block.run.as_deref()?;
                if run.state.may_be_running() {
                    return None;
                }
                run.outcome.as_ref()
            }
            None => match view
                .left()
                .iter()
                .rfind(|left| left.block == block)?
                .why
                .known()
            {
                Some(LeftWhy::Ended { outcome }) => Some(outcome),
                _ => None,
            },
        };
        let known = outcome.and_then(|outcome| outcome.known());
        Some(known.cloned().unwrap_or(Outcome::Unobserved))
    }
}
