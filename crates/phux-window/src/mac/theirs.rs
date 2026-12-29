//! A screen, or a program that was started for its tile.

use std::future::pending;
use std::io::{Error, Result};
use std::path::Path;
use std::time::{Duration, Instant};

use phux_resource::creator::{Call, CallFailed, Start, Stop};
use phux_tile::{Said, Voice};
use tokio::task::spawn_blocking;

use super::keys::Keyboard;
use super::screen::{Screen, Target};
use super::{allowed, desktop, tree};
use crate::declare::{APP, FILM, OUTPUTS, Of, Options};
use crate::desk::Joined;
use crate::methods::{Node, args, failed, says};
use crate::view::View;

/// How often it is looked whether it is still there.
const LOOKS_EVERY: Duration = Duration::from_secs(3);
const ENDS_EVERY: Duration = Duration::from_millis(50);

/// What is known of it beside its pictures. A program that was started for the
/// tile ends with this, also when the tile never began.
#[derive(Debug)]
pub(crate) struct Theirs {
    target: Target,
}

impl Drop for Theirs {
    fn drop(&mut self) {
        if let Target::Program(pid) = self.target
            && desktop::runs(pid)
        {
            desktop::kills(pid);
        }
    }
}

async fn waits<T: Send + 'static>(what: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    spawn_blocking(what)
        .await
        .unwrap_or_else(|why| Err(Error::other(why)))
}

/// The tree of that program. Its frames are in pixels of the picture of its
/// front window, which is so many of them wide.
fn read(pid: i32, width: f64) -> Result<serde_json::Value> {
    let all = desktop::windows()?;
    let window = all
        .iter()
        .find(|window| window.pid == pid && window.is_seen);
    let window = window.ok_or_else(|| Error::other("it shows no window"))?;
    tree::read(pid, (window.x, window.y), width / window.width)
}

impl Theirs {
    /// Wait until it is no longer there.
    pub(crate) async fn gone(&self) -> Error {
        let Target::Program(pid) = self.target else {
            return pending().await;
        };
        while desktop::runs(pid) {
            tokio::time::sleep(LOOKS_EVERY).await;
        }
        Error::other("it was closed")
    }

    #[expect(clippy::unused_self, reason = "Linux asks the same of its own")]
    pub(crate) fn may_act(&self) -> std::result::Result<(), &'static str> {
        allowed::acts()
    }

    /// Whether that was all to do for `call`.
    pub(crate) async fn asked(
        &self,
        view: &View,
        request: u64,
        call: &Call,
    ) -> std::result::Result<bool, CallFailed> {
        let Target::Program(pid) = self.target else {
            return Ok(false);
        };
        match call.method.as_str() {
            "tree" => {
                let (voice, width) = (view.voice.clone(), f64::from(view.size.width));
                // That takes a while, and the film goes on.
                tokio::task::spawn_local(async move {
                    match waits(move || read(pid, width)).await {
                        Ok(tree) => says(&voice, request, &tree),
                        Err(why) => voice.say(Said::Answer(request, Err(failed(why)))),
                    }
                });
                Ok(true)
            }
            "click" => {
                let Ok(Node { node }) = args(call) else {
                    return Ok(false);
                };
                let pressed = waits(move || tree::press(pid, &node)).await;
                if let Some((x, y)) = pressed.map_err(failed)? {
                    view.screen.clicks_at(x, y).map_err(failed)?;
                }
                says(&view.voice, request, &serde_json::json!({}));
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// Have the program quit if it was started for this tile. All else stays.
    /// One that does not is ended.
    pub(crate) async fn ends(self, stop: Stop) {
        let Target::Program(pid) = self.target else {
            return;
        };
        if let Stop::Ask { within_ms } = stop {
            let ends = Instant::now() + Duration::from_millis(within_ms.into());
            let _ = waits(move || desktop::quit(pid)).await;
            while desktop::runs(pid) && Instant::now() < ends {
                tokio::time::sleep(ENDS_EVERY).await;
            }
        }
    }
}

/// Which one is meant, and what it is called.
fn target(start: &Start) -> Result<(Theirs, String)> {
    let is = |target, name| Ok((Theirs { target }, name));
    if start.flavor.as_str() == APP {
        let Options { argv, cwd, .. } = serde_json::from_slice(&start.options.bytes)?;
        let cwd = cwd.or_else(|| start.hints.directory.clone());
        let pid = desktop::starts(&argv, cwd.as_deref())?;
        let name = argv.first().map(Path::new).and_then(Path::file_stem);
        let name = name.unwrap_or_default().to_string_lossy().into_owned();
        return is(Target::Program(pid), name);
    }
    let Of { of } = serde_json::from_slice(&start.options.bytes)?;
    let number = of.as_deref().unwrap_or("1").parse::<usize>();
    let number = number.ok().and_then(|number| number.checked_sub(1));
    let number = number.ok_or_else(|| Error::other("screens of a Mac are 1, 2 and so on"))?;
    is(Target::Screen(number), "Screen".to_owned())
}

pub(crate) async fn join(start: &Start, home: &Path, voice: &Voice) -> Result<Joined> {
    if start.flavor.as_str() == APP {
        // Nobody is asked for a permission that would not help.
        let options: Options = serde_json::from_slice(&start.options.bytes)?;
        desktop::program(&options.argv)?;
    }
    // Nothing is started that could not be shown.
    allowed::sees().map_err(Error::other)?;
    let (start, home) = (start.clone(), home.to_owned());
    let (theirs, title) = waits(move || target(&start)).await?;
    let target = theirs.target;
    let screen = waits(move || Screen::of(target, home)).await?;
    let outputs = match target {
        Target::Screen(_) => FILM,
        Target::Program(_) => OUTPUTS,
    };
    Ok(Joined {
        view: View::of(screen, Keyboard::default(), None, outputs, voice)?,
        title,
        theirs,
    })
}
