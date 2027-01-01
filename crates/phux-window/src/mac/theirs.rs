//! A screen, a window that is open, or a program that was started for its tile.

use std::future::pending;
use std::io::{Error, Result};
use std::path::Path;
use std::time::{Duration, Instant};

use phux_resource::creator::{Call, CallFailed, Start, Stop};
use phux_tile::{Said, Voice};
use tokio::sync::watch;
use tokio::task::spawn_blocking;

use super::keys::Keyboard;
use super::screen::{Screen, Target, window};
use super::{allowed, desktop, tree};
use crate::declare::{APP, OUTPUTS, Of, Open, Options, WINDOW};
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
    /// Whether the window that is shown was closed.
    closed: Option<watch::Receiver<bool>>,
}

/// Look now and then whether that window was closed, until nobody asks any more.
fn watches(window: phux_screen::Window) -> watch::Receiver<bool> {
    let (says, closed) = watch::channel(false);
    std::thread::spawn(move || {
        let held = tree::Held::of(&window);
        let is_there =
            || desktop::runs(window.pid) && phux_screen::is_open(window.id) && !held.is_closed();
        while is_there() && !says.is_closed() {
            std::thread::park_timeout(LOOKS_EVERY);
        }
        says.send_replace(true);
    });
    closed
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

/// What of a program is read and pressed: all of it if it was started for the
/// tile, and else that window alone. And the window that is seen.
fn root(target: Target) -> Result<(tree::Root, phux_screen::Window)> {
    let shown = window(target).ok_or_else(|| Error::other("it shows no window"))?;
    let root = match target {
        Target::Program(pid) => tree::Root::Program(pid),
        _ => tree::Root::Window(shown.meant),
    };
    Ok((root, shown.seen))
}

/// The tree of that. Its frames are in pixels of the picture of the window, which
/// is so many of them wide.
fn read(target: Target, width: f64) -> Result<serde_json::Value> {
    let (root, window) = root(target)?;
    tree::read(&root, (window.x, window.y), width / window.width)
}

impl Theirs {
    /// Wait until it is no longer there.
    pub(crate) async fn gone(&self) -> Error {
        match (&self.closed, self.target) {
            (Some(closed), _) => {
                // It always says so before it goes.
                let _ = closed.clone().wait_for(|is_closed| *is_closed).await;
            }
            (None, Target::Program(pid)) => {
                while desktop::runs(pid) {
                    tokio::time::sleep(LOOKS_EVERY).await;
                }
            }
            (None, _) => return pending().await,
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
        if target.pid().is_none() {
            return Ok(false);
        }
        match call.method.as_str() {
            "tree" => {
                let (voice, width) = (view.voice.clone(), f64::from(view.size.width));
                // That takes a while, and the film goes on.
                tokio::task::spawn_local(async move {
                    match waits(move || read(target, width)).await {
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
                let pressed = waits(move || tree::press(&root(target)?.0, &node)).await;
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

/// The front window of the program that is called so, or the front one of those
/// with `title` in theirs.
fn named<'a>(
    all: &'a [phux_screen::Window],
    program: &str,
    title: Option<&str>,
) -> Result<&'a phux_screen::Window> {
    let (name, part) = (program.to_lowercase(), title.unwrap_or("").to_lowercase());
    let mut of_it = all
        .iter()
        .filter(|one| one.program.to_lowercase() == name)
        .peekable();
    if of_it.peek().is_none() {
        return Err(Error::other(format!(
            "no window of {program} is on the screen of that Mac now. If it is open, it may be \
             minimized, hidden or on another space, as it is while something else is full \
             screen. Bring it into view and try again"
        )));
    }
    let found = of_it.find(|one| one.title.to_lowercase().contains(&part));
    found.ok_or_else(|| Error::other(format!("no window of {program} has that in its title")))
}

/// Which one is meant, and what it is called.
fn target(start: &Start) -> Result<(Theirs, String)> {
    let is = |target, name| {
        let closed = None;
        Ok((Theirs { target, closed }, name))
    };
    if start.flavor.as_str() == APP {
        let Options { argv, cwd, .. } = serde_json::from_slice(&start.options.bytes)?;
        let cwd = cwd.or_else(|| start.hints.directory.clone());
        let pid = desktop::starts(&argv, cwd.as_deref())?;
        let name = argv.first().map(Path::new).and_then(Path::file_stem);
        let name = name.unwrap_or_default().to_string_lossy().into_owned();
        return is(Target::Program(pid), name);
    }
    if start.flavor.as_str() == WINDOW {
        let Open { program, title } = serde_json::from_slice(&start.options.bytes)?;
        let all = phux_screen::windows();
        let window = named(&all, &program, title.as_deref())?;
        // Everyone in the session reads this, so it is not the title of the window.
        let name = window.program.clone();
        let theirs = Theirs {
            target: Target::Window(window.id, window.pid),
            closed: Some(watches(window.clone())),
        };
        return Ok((theirs, name));
    }
    let Of { of } = serde_json::from_slice(&start.options.bytes)?;
    let number = of.as_deref().unwrap_or("1").parse::<usize>();
    let number = number.ok().and_then(|number| number.checked_sub(1));
    let number = number.ok_or_else(|| Error::other("screens of a Mac are 1, 2 and so on"))?;
    is(Target::Screen(number), "Screen".to_owned())
}

pub(crate) async fn join(start: &Start, _: &Path, voice: &Voice) -> Result<Joined> {
    if start.flavor.as_str() == APP {
        // Nobody is asked for a permission that would not help.
        let options: Options = serde_json::from_slice(&start.options.bytes)?;
        desktop::program(&options.argv)?;
    }
    // Nothing is started that could not be shown.
    allowed::sees().map_err(Error::other)?;
    let start = start.clone();
    let (theirs, title) = waits(move || target(&start)).await?;
    let target = theirs.target;
    let screen = waits(move || Screen::of(target)).await?;
    Ok(Joined {
        view: View::of(screen, Keyboard::default(), None, OUTPUTS, voice)?,
        title,
        theirs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_found_by_its_program_and_its_title() -> Result<()> {
        let window = |id, program: &str, title: &str| phux_screen::Window {
            id,
            pid: 1,
            program: program.to_owned(),
            title: title.to_owned(),
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
        };
        let all = [
            window(1, "Mail", "Inbox"),
            window(2, "Safari", "News"),
            window(3, "Safari", "phux Docs"),
        ];
        assert_eq!(named(&all, "safari", None)?.id, 2);
        assert_eq!(named(&all, "Safari", Some("docs"))?.id, 3);
        assert!(named(&all, "Safari", Some("Inbox")).is_err());
        assert!(named(&all, "Saf", None).is_err());
        Ok(())
    }
}
