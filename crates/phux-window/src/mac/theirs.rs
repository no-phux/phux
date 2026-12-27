//! A window, a screen, or a program that was started for its tile.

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
use crate::declare::{APP, Of, Options, SCREEN};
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

fn is_there(target: Target) -> Result<bool> {
    Ok(match target {
        Target::Screen(_) => true,
        Target::Program(pid) => desktop::runs(pid),
        Target::Window(id) => desktop::windows()?.iter().any(|window| window.id == id),
    })
}

/// The program that has it, and where its window is: left, top and width.
fn window_of(target: Target) -> Result<(i32, (f64, f64), f64)> {
    let all = desktop::windows()?;
    let window = all.iter().find(|window| match target {
        Target::Window(id) => window.id == id,
        Target::Program(pid) => window.pid == pid && window.is_seen,
        Target::Screen(_) => false,
    });
    let window = window.ok_or_else(|| Error::other("it shows no window"))?;
    Ok((window.pid, (window.x, window.y), window.width))
}

impl Theirs {
    /// Wait until it is no longer there.
    pub(crate) async fn gone(&self) -> Error {
        let target = self.target;
        if matches!(target, Target::Screen(_)) {
            return pending().await;
        }
        loop {
            tokio::time::sleep(LOOKS_EVERY).await;
            let there = waits(move || is_there(target)).await.unwrap_or(true);
            if !there {
                break;
            }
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
        let target = self.target;
        match call.method.as_str() {
            "tree" => {
                let (voice, width) = (view.voice.clone(), f64::from(view.size.width));
                // That takes a while, and the film goes on.
                tokio::task::spawn_local(async move {
                    let tree = waits(move || {
                        let (pid, corner, points) = window_of(target)?;
                        tree::read(pid, corner, width / points)
                    });
                    match tree.await {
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
                let pressed = waits(move || {
                    let (pid, ..) = window_of(target)?;
                    tree::press(pid, &node)
                });
                if let Some((x, y)) = pressed.await.map_err(failed)? {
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
    if start.flavor.as_str() == SCREEN {
        let number = of.as_deref().unwrap_or("1").parse::<usize>();
        let number = number.ok().and_then(|number| number.checked_sub(1));
        let number = number.ok_or_else(|| Error::other("screens of a Mac are 1, 2 and so on"))?;
        return is(Target::Screen(number), "Screen".to_owned());
    }
    let name = of.ok_or_else(|| Error::other("say which window: PROGRAM or PROGRAM:TITLE"))?;
    let all = desktop::windows()?;
    let window = desktop::named(&all, &name);
    let window = window.ok_or_else(|| Error::other(format!("no window is called {name}")))?;
    is(Target::Window(window.id), name)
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
    Ok(Joined {
        view: View::of(screen, Keyboard::default(), None, voice)?,
        title,
        theirs,
    })
}
