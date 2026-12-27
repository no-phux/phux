//! `phux share create`.

use std::path::{Path, PathBuf};

use phux_client::blocks::{LinkError, same};
use phux_client_core::blocks::{OpenTab, Opening, Request};
use phux_core::block::{FlavorRef, NameError, OnEnd, Opaque, PlaceAt};
use phux_core::session::Attrs;
use phux_core::{SessionKey, SessionLifetime};
use phux_protocol::share::path::DEFAULT_EXCLUDES;
use phux_share::words::Options;
use phux_share::{CREATOR, FLAVOR, JSON};

use super::super::open::{beside, is_taken, put, say_made};
use super::super::{Done, EXIT_USAGE, Refusal, Two, codes};
use crate::commands::SpawnSplit;
use crate::commands::attach::far;

/// Where shares are: with whoever sees another session, one in it would be
/// shared too.
const SESSION: &str = "shares";

pub(super) async fn create(
    mut two: Two,
    path: &Path,
    name: Option<String>,
    leave_out: Vec<String>,
    is_here: bool,
) -> Done {
    let (options, called) = options(path, leave_out)?;
    let name = name.unwrap_or(called);
    if !two.called(&name).await?.is_empty() {
        let message = format!("there is something called {name} already");
        let remedy = "give it another name with `--name`";
        return Err(Refusal::new(
            codes::USAGE_ERROR,
            message,
            remedy,
            EXIT_USAGE,
        ));
    }
    let mut share = opening(&options)?;
    share.block.name = Some(name);
    // One whose folder is away says so, and can be started again.
    share.block.on_end = OnEnd::Keep;
    let made = if is_here {
        let at = beside(&mut two, ".", SpawnSplit::Vertical, 0.5).await;
        put(&mut two, share, None, at).await?
    } else {
        in_shares(&mut two, share).await?
    };
    Ok(say_made(&two, made))
}

fn refused(why: impl Into<String>) -> Refusal {
    let remedy = "`phux share create --help` says what can be shared";
    Refusal::new(codes::USAGE_ERROR, why, remedy, EXIT_USAGE)
}

/// What to share, and what it is called.
fn options(path: &Path, leave_out: Vec<String>) -> Result<(Options, String), Refusal> {
    let whole = if far::asked().is_some() {
        there(path)?
    } else {
        here(path)?
    };
    let text = |path: &Path| {
        let text = path.to_str().map(str::to_owned);
        text.ok_or_else(|| refused(format!("{} is no text", path.display())))
    };
    let called = whole.path.file_name().map(Path::new);
    let called = text(called.ok_or_else(|| refused("this folder can't be shared"))?)?;
    let (folder, only) = match whole.path.parent().filter(|_| whole.is_file) {
        Some(parent) => (parent, Some(called.clone())),
        None => (&*whole.path, None),
    };
    let own = |leave_out: Vec<String>| {
        let names = DEFAULT_EXCLUDES.iter().map(ToString::to_string);
        names.chain(leave_out).collect()
    };
    let options = Options {
        folder: text(folder)?,
        only,
        leave_out: (!leave_out.is_empty()).then(|| own(leave_out)),
    };
    Ok((options, called))
}

struct Whole {
    path: PathBuf,
    is_file: bool,
}

/// A path of this computer. A folder that is missing is made.
fn here(path: &Path) -> Result<Whole, Refusal> {
    let failed = |why: std::io::Error| refused(format!("{}: {why}", path.display()));
    if !path.exists() {
        std::fs::create_dir_all(path).map_err(failed)?;
    }
    let path = path.canonicalize().map_err(failed)?;
    Ok(Whole {
        is_file: !path.is_dir(),
        path,
    })
}

/// A folder of another computer, which knows best whether it is there.
fn there(path: &Path) -> Result<Whole, Refusal> {
    if !path.is_absolute() {
        return Err(refused(
            "give the whole path of a folder on another computer",
        ));
    }
    Ok(Whole {
        path: path.to_owned(),
        is_file: false,
    })
}

fn opening(options: &Options) -> Result<Opening, LinkError> {
    let broken = |why: NameError| LinkError::Nonsense(why.to_string());
    let made_by = FlavorRef {
        creator: CREATOR.parse().map_err(broken)?,
        flavor: FLAVOR.parse().map_err(broken)?,
        from: None,
        base: None,
    };
    let bytes = serde_json::to_vec(options);
    let bytes = bytes.map_err(|why| LinkError::Nonsense(why.to_string()))?;
    let options = Opaque {
        format: JSON.into(),
        bytes: bytes.into(),
    };
    Ok(Opening::new(made_by, options))
}

/// Open it in the session of shares, which is made for the first one.
async fn in_shares(two: &mut Two, share: Opening) -> Result<super::super::open::Made, Refusal> {
    if two.session(SESSION).await?.is_none() {
        let tabs = [OpenTab::of(share.clone())];
        let lifetime = SessionLifetime::Persistent;
        let create = Request::create_session(SESSION.into(), lifetime, Attrs::default(), &tabs);
        match two.link.done(&create).await {
            // Another one was made just then.
            Err(why) if is_taken(&why) => {}
            applied => return two.made(&applied?).await,
        }
    }
    let session = two.known_session(SESSION).await?.session.key;
    let session: SessionKey = same(&session).map_err(LinkError::from)?;
    let at = PlaceAt::NewTab {
        session,
        index: None,
        name: None,
    };
    put(two, share, None, Ok(at)).await
}
