//! What is on the screen of whoever sits at this computer, in a tile.

use std::io::{Error, Result};
use std::path::Path;
use std::time::Duration;

use phux_core::block::Outcome;
use phux_resource::creator::{Call, CallFailed, Report, Start, Status, Stop, status_line};
use phux_tile::{Order, Said, Voice, failed_at};
use tokio::sync::mpsc;

use crate::declare::LOOK;
#[cfg(target_os = "linux")]
use crate::linux::theirs::{Theirs, join};
#[cfg(target_os = "macos")]
use crate::mac::theirs::{Theirs, join};
use crate::notice::{Notice, SEEN, USED};
use crate::view::{View, until};

const JOINS_WITHIN: Duration = Duration::from_secs(20);
/// How a program is ended whose tile ended by itself.
const ASKS: Stop = Stop::Ask { within_ms: 2000 };

/// One that is shown.
pub(crate) struct Joined {
    pub(crate) view: View,
    pub(crate) title: String,
    pub(crate) theirs: Theirs,
}

/// Show it until the tile is closed or it is gone. What phux did not start stays
/// as it is.
pub(crate) async fn lives(
    start: &Start,
    home: &Path,
    voice: &Voice,
    mut told: mpsc::UnboundedReceiver<Order>,
) -> Said {
    let joined = tokio::time::timeout(JOINS_WITHIN, join(start, home, voice)).await;
    let joined = joined.unwrap_or_else(|_| Err(Error::other("the screen does not answer")));
    let mut joined = match joined {
        Ok(joined) => joined,
        Err(why) => return failed_at("screen", why.to_string()),
    };
    let status = Status {
        title: status_line(&joined.title),
        ..Status::default()
    };
    let tell = || voice.say(Said::Report(Report::BlockStatus(status.clone())));
    voice.say(Said::Started(Ok(())));
    tell();
    let mut notice = Notice::default();
    let stop = loop {
        let quiet = notice.ends();
        let done = tokio::select! {
            gone = joined.view.goes_on() => gone,
            why = joined.theirs.gone() => Err(why),
            () = until(quiet) => {
                notice.closes().await;
                Ok(())
            }
            order = told.recv() => match order {
                None => break Some(Stop::Now),
                Some(Order::Stop(stop)) => break Some(stop),
                Some(order) => {
                    if matches!(order, Order::Again) {
                        tell();
                    }
                    joined.does(&mut notice, order).await
                }
            },
        };
        if let Err(why) = done {
            tracing::warn!(%why, "what a tile shows is gone");
            break None;
        }
    };
    joined.view.lets_go().ok();
    notice.closes().await;
    let ok = stop.is_some();
    // What was started for the tile ends with it, whyever that ended.
    joined.theirs.ends(stop.unwrap_or(ASKS)).await;
    Said::Over(Outcome::Finished { ok })
}

impl Joined {
    async fn does(&mut self, notice: &mut Notice, order: Order) -> Result<()> {
        match &order {
            Order::Watched(_, true) if !self.view.is_watched() => notice.says(SEEN).await,
            Order::Call(_, call) if call.method.as_str() == LOOK => notice.says(SEEN).await,
            Order::Input(_) => {
                let refused = self.theirs.may_act().err();
                notice.says(refused.unwrap_or(USED)).await;
            }
            _ => {}
        }
        if let Some(Order::Call(request, call)) = self.view.does(order)?
            && let Err(failed) = self.asked(notice, request, &call).await
        {
            self.view.voice.say(Said::Answer(request, Err(failed)));
        }
        Ok(())
    }

    async fn asked(
        &mut self,
        notice: &mut Notice,
        request: u64,
        call: &Call,
    ) -> std::result::Result<(), CallFailed> {
        let method = call.method.as_str();
        if !matches!(method, "copy" | "tree") {
            let refused = |why: &str| CallFailed::Refused {
                why: why.to_owned(),
            };
            self.theirs.may_act().map_err(refused)?;
        }
        if method != "tree" {
            notice.says(USED).await;
        }
        if self.theirs.asked(&self.view, request, call).await? {
            return Ok(());
        }
        self.view.asked(request, call).await
    }
}
