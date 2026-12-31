//! `phux new` and `phux spawn`.

use std::io::IsTerminal as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use phux_client::blocks::{BlockRow, LinkError, same, terminal};
use phux_client::project_identity::discover;
use phux_client::spawn::parse_idempotency_key;
use phux_client_core::blocks::{OpenTab, Opening, Request};
use phux_core::block::{BlockKey, Notices, OnEnd, Open, Outcome, Parent, PlaceAt, RunState};
use phux_core::resource::TerminalLaunch;
use phux_core::session::Attrs;
use phux_core::{SessionKey, SessionLifetime};
use phux_protocol::v2 as wire;
use phux_protocol::wire::frame::{AttachTarget, SessionLifetime as Asked};
use serde::Serialize;

use super::attach::shown_last;
use super::opener::What;
use super::window;
use super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Server, codes, without};
use crate::commands::attach::far;
use crate::commands::new::{
    check_name, name_taken, new_session_name, requested_session_name, session_lifetime,
};
use crate::commands::{NewArgs, NotifyModeArg, SpawnArgs, SpawnSplit};

/// How long somebody waits to hear that a program could not be started.
const STARTS_WITHIN: Duration = Duration::from_secs(10);
const SAYS_WHY_WITHIN: Duration = Duration::from_secs(1);

/// What `--json` answers for a block that was made. Its first fields are those
/// of a 1.x server.
#[derive(Debug, Serialize)]
pub(super) struct Made {
    schema_version: u32,
    /// The number of the new block, `@N`. Absent when nothing was made in the
    /// session.
    pub(super) terminal_id: Option<u64>,
    /// The computer it is on, when that is another one: from here the block is
    /// `SATELLITE/@N`.
    pub(super) satellite: Option<String>,
    /// The number of its tile on this computer, when `--satellite` made it on
    /// that one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) shown_as: Option<u32>,
    /// The session it is in. Absent when a repeated request finds its block
    /// gone.
    pub(super) session: Option<String>,
    /// Whether it was made before, by the same request.
    replayed: bool,
    /// That phux's server was started for it on that computer.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    started_server: bool,
    pub(super) block: Option<BlockRow>,
}

/// A terminal as the arguments ask for it. It starts in the folder of the
/// caller, unless that is on another computer.
pub(super) fn opening(
    argv: Vec<String>,
    cwd: Option<PathBuf>,
    env: Vec<(String, String)>,
    restore: Option<Vec<u8>>,
) -> Result<Opening, LinkError> {
    terminal(TerminalLaunch {
        argv,
        cwd: cwd.or_else(|| {
            if far::asked().is_some() {
                return None;
            }
            std::env::current_dir().ok()
        }),
        env,
        restore,
        ..TerminalLaunch::default()
    })
}

/// Nothing, for a block that has gone: a program that ends at once may take it
/// away at any point.
fn or_gone<T>(why: Refusal) -> Result<Option<T>, Refusal> {
    let is_gone = why.err.code == codes::NO_SUCH_TARGET;
    if is_gone { Ok(None) } else { Err(why) }
}

/// What a session made for a folder of this computer records of it.
pub(super) fn attrs_at(cwd: &Path) -> Attrs {
    let host = crate::commands::ls::local_hostname();
    Attrs {
        repository: discover(cwd, &host, None).map(Box::new),
        ..Attrs::default()
    }
}

/// A terminal to open, and where. `spawn` and `launch` both ask through this.
pub(super) struct ToMake {
    pub argv: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub env: Vec<(String, String)>,
    /// Provenance a later run of the same block needs.
    pub restore: Option<Vec<u8>>,
    pub keep: bool,
    /// What a person hears of it; what its session says if left out.
    pub notices: Option<Notices>,
    /// What it counts as started by, if that is not the caller.
    pub parent: Option<Parent>,
    pub operation: Option<wire::OperationId>,
    pub at: Result<PlaceAt, Refusal>,
}

pub(super) fn named(key: Option<&str>) -> Result<Option<wire::OperationId>, Refusal> {
    let key = key.map(parse_idempotency_key).transpose();
    let key = key.map_err(|why| {
        let remedy = "generate one with `openssl rand -hex 16`, and use it again only for the \
                      same request";
        Refusal::new(codes::INVALID_IDEMPOTENCY_KEY, why.to_string(), remedy, 2)
    })?;
    Ok(key.map(|key| wire::OperationId::from_bytes(*key.as_bytes())))
}

impl Server {
    pub(super) async fn session_names(&mut self) -> Result<Vec<String>, Refusal> {
        let host = self.host().await?;
        let lines = host.sessions.iter();
        Ok(lines.map(|line| line.session.name.clone()).collect())
    }

    /// Ask for something new, as `operation` if it has a name.
    pub(super) async fn make(
        &mut self,
        operation: Option<wire::OperationId>,
        request: &Request,
    ) -> Result<wire::Applied, LinkError> {
        match operation {
            Some(operation) => self.link.done_as(operation, request).await,
            None => self.link.done(request).await,
        }
    }

    /// What a request did, if it was carried out before.
    pub(super) async fn done_before(
        &mut self,
        operation: Option<wire::OperationId>,
    ) -> Result<Option<wire::Applied>, Refusal> {
        Ok(match operation {
            Some(operation) => self.link.became(operation).await?,
            None => None,
        })
    }

    /// Whether the program of a block has yet to say that it runs.
    fn starts(&self, block: BlockKey) -> bool {
        let block = self.link.mirror().view().and_then(|view| view.block(block));
        let run = block.and_then(|block| block.run.as_ref());
        run.is_some_and(|run| run.state == RunState::Starting)
    }

    /// What a block says of itself, in words, once it did not start. That comes
    /// a moment after the outcome.
    async fn said_why(&mut self, block: BlockKey) -> Option<String> {
        let words = async {
            loop {
                let view = self.link.mirror().view();
                let status = view.and_then(|view| view.live_of(block)?.status.as_ref());
                if let Some(note) = status.and_then(|status| status.note.clone()) {
                    return Some(note);
                }
                self.link.next().await.ok()?;
            }
        };
        tokio::time::timeout(SAYS_WHY_WITHIN, words).await.ok()?
    }

    /// The JSON of a block that was made, unless its program did not start. A
    /// browser takes a moment to say so.
    pub(super) async fn started(&mut self, found: &wire::Match) -> Result<BlockRow, Refusal> {
        let mut row = self.row(found).await?;
        let key: BlockKey = same(&found.block.block).map_err(LinkError::from)?;
        if self.starts(key) {
            let runs = async {
                while self.starts(key) {
                    self.link.next().await?;
                }
                Ok::<_, LinkError>(())
            };
            // What takes longer still is there, and says itself that it starts.
            if let Ok(over) = tokio::time::timeout(STARTS_WITHIN, runs).await {
                over?;
            }
            row = self.row(found).await?;
        }
        let block = self.link.mirror().view().and_then(|view| view.block(key));
        let outcome = block.and_then(|block| block.run.as_ref()?.outcome.as_ref());
        let Some(Open::Known(Outcome::NotStarted { stage, errno })) = outcome else {
            return Ok(row);
        };
        let why = errno.map(std::io::Error::from_raw_os_error);
        let why = why.map_or_else(|| stage.clone(), |why| why.to_string());
        let why = self.said_why(key).await.unwrap_or(why);
        let at = super::asks::at_of(found.alias.0);
        Err(Refusal::new(
            codes::SPAWN_FAILED,
            format!("the program of {at} did not start: {why}"),
            format!("{at} is kept: `phux rm --yes {at}` takes it away"),
            EXIT_FAILURE,
        ))
    }

    /// The block a request made, as JSON has it. It may have ended already.
    pub(super) async fn made(&mut self, applied: &wire::Applied) -> Result<Made, Refusal> {
        let (session, block) = match applied.blocks.first() {
            None => (applied.session, None),
            Some(made) => {
                let words = format!("^{}", made.block.block);
                let found = self.block(&words).await.map(Some).or_else(or_gone)?;
                let row = match &found {
                    Some(found) => self.started(found).await.map(Some).or_else(or_gone)?,
                    None => None,
                };
                (found.map(|found| found.session), Some((made.alias, row)))
            }
        };
        let host = self.host().await?;
        let mut lines = host.sessions.iter();
        let line = lines.find(|line| Some(line.session.key) == session);
        Ok(Made {
            schema_version: 1,
            satellite: far::asked(),
            shown_as: None,
            terminal_id: block.as_ref().map(|(alias, _)| alias.0.into()),
            session: line.map(|line| line.session.name.clone()),
            replayed: applied.again,
            started_server: far::has_started(),
            block: block.and_then(|(_, row)| row),
        })
    }
}

/// Whether nothing was made because a session has that name.
pub(super) fn is_taken(why: &LinkError) -> bool {
    let LinkError::Refused(no) = why else {
        return false;
    };
    no.refusal
        .as_ref()
        .is_some_and(|why| why.reason == "name_taken")
}

pub(super) async fn new(mut server: Server, args: NewArgs) -> Done {
    let json = args.json;
    let operation = named(args.idempotency_key.as_deref())?;
    let name = match requested_session_name(args.name, args.session, json) {
        Ok(name) => name,
        // It has said why.
        Err(code) => return Ok(code),
    };
    let name = match name {
        Some(name) => {
            check_name(&name)?;
            name
        }
        None => new_session_name(&server.session_names().await?),
    };
    let shown = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    if !json && !shown {
        let message = "this is no terminal to show the session in";
        let remedy = "pass `--json` to make it and leave it running";
        return Err(Refusal::new(codes::USAGE_ERROR, message, remedy, 2));
    }
    if !json {
        server.check_outside().await?;
    }
    let env = args
        .env
        .into_iter()
        .map(|one| (one.key, one.value))
        .collect();
    let here = args.cwd.clone().or_else(|| std::env::current_dir().ok());
    let here = here.filter(|_| far::asked().is_none());
    let attrs = here.as_deref().map_or_else(Attrs::default, attrs_at);
    let notices = args.notify.map(NotifyModeArg::notices);
    let mut tab = opening(args.command, args.cwd, env, None)?;
    tab.block.notices = notices;
    let tabs = if args.empty {
        vec![]
    } else {
        vec![OpenTab::of(tab)]
    };
    let lifetime = match session_lifetime(args.empty, args.ephemeral) {
        Asked::Ephemeral => SessionLifetime::Ephemeral,
        _ => SessionLifetime::Persistent,
    };
    let create = Request::create_session(name.clone(), lifetime, attrs, &tabs);
    let applied = match server.make(operation, &create).await {
        Err(why) if is_taken(&why) => return Err(name_taken(&name)),
        applied => applied?,
    };
    if let (Some(notices), Some(session)) = (notices, applied.session) {
        let session = same(&session).map_err(LinkError::from)?;
        let set = Request::session_notices(session, notices);
        // Its program may have ended, and an ephemeral session with it.
        server.done(&set).await.map(Some).or_else(or_gone)?;
    }
    if !json {
        return server.present(AttachTarget::ByName(name), None).await;
    }
    let made = server.made(&applied).await?;
    Ok(crate::output::json(&made))
}

pub(super) async fn spawn(mut server: Server, args: SpawnArgs) -> Done {
    if let Some(computer) = args.satellite.clone() {
        return super::spawn_there::spawn(server, &computer, args).await;
    }
    without(&[(
        "--idempotency-key",
        args.display && args.idempotency_key.is_some(),
        "leave out one of the two: `--display` makes two blocks, and a key is for one",
    )])?;
    let operation = named(args.idempotency_key.as_deref())?;
    let at = where_to(
        &mut server,
        args.target.as_deref(),
        args.session.as_deref(),
        args.split,
        args.ratio,
    )
    .await;
    // One that is gone still answers a request that was carried out before.
    let (parent, at) = match (args.parent.as_deref(), at) {
        (Some(parent), Ok(at)) => match server.parent(parent).await {
            Ok((parent, home)) => (Some(parent), Ok(with_its_parent(&args, at, home))),
            Err(why) => (None, Err(why)),
        },
        (_, at) => (None, at),
    };
    let keep = args.retain.is_some();
    let notices = args.notify.map(NotifyModeArg::notices);
    let made = if let (Some(browser), Some(url)) = (&args.app, &args.browser) {
        let mut page = page_at(&mut server, browser, url, &args.command).await?;
        keeps(&mut page, keep, parent);
        page.block.notices = notices;
        put(&mut server, page, operation, at).await?
    } else if let Some(name) = args.app {
        let mut app = window::app(name, args.command, args.cwd)?;
        keeps(&mut app, keep, parent);
        app.block.notices = notices;
        put(&mut server, app, operation, at).await?
    } else if let Some(name) = &args.window {
        let mut screen = window::shown(name)?;
        keeps(&mut screen, keep, parent);
        screen.block.notices = notices;
        put(&mut server, screen, operation, at).await?
    } else {
        let want = ToMake {
            argv: args.command,
            cwd: args.cwd.map(PathBuf::from),
            env: Vec::new(),
            restore: None,
            keep,
            notices,
            parent,
            operation,
            at,
        };
        if args.display {
            window::with_a_screen(&mut server, want).await?
        } else {
            make_terminal(&mut server, want).await?
        }
    };
    Ok(say_made(&server, made))
}

pub(super) fn say_made(server: &Server, made: Made) -> ExitCode {
    if server.json {
        return crate::output::json(&made);
    }
    let at = made
        .terminal_id
        .and_then(|id| u32::try_from(id).ok())
        .map_or_default(|id| far::address(&phux_protocol::ids::ResourceId::local(id)));
    match made.session {
        Some(session) => created!(at, "made {at} in {session}"),
        None => created!(at, "made {at}, which has ended"),
    }
    ExitCode::SUCCESS
}

/// What people call a browser here. Which one shows a page is for whoever runs
/// the server to say, so a name only says that it is one.
const BROWSERS: [&str; 4] = ["chrome", "google chrome", "google-chrome", "chromium"];

/// A web page at `url`.
async fn page_at(
    server: &mut Server,
    browser: &str,
    url: &str,
    args: &[String],
) -> Result<Opening, Refusal> {
    const REMEDY: &str = "name `chrome` and nothing after `--`; the settings of the plugin that \
                          shows web pages say which browser does, and with what";
    let refused = |why| Refusal::new(codes::USAGE_ERROR, why, REMEDY, EXIT_USAGE);
    if !BROWSERS.contains(&&*browser.to_ascii_lowercase()) {
        let why = format!(
            "a page cannot say to run {}",
            crate::output::quoted(browser)
        );
        return Err(refused(why));
    }
    if !args.is_empty() {
        let why = "a page cannot say what its browser is started with".to_owned();
        return Err(refused(why));
    }
    server.opening(What::Address(url)).await
}

/// `phux agent app run chrome --browser URL`: the page is beside the block this
/// was typed in, or beside `pane`, and stays when this ends.
pub(super) async fn program(
    mut server: Server,
    pane: Option<&str>,
    (name, url): (String, Option<String>),
    args: Vec<String>,
) -> Done {
    let opening = match url {
        Some(url) => page_at(&mut server, &name, &url, &args).await?,
        None => window::app(name, args, None)?,
    };
    let at = beside(&mut server, pane.unwrap_or("."), SpawnSplit::Vertical, 0.5).await;
    let made = put(&mut server, opening, None, at).await?;
    Ok(say_made(&server, made))
}

/// Make the terminal and say what was made. A place that is gone still
/// answers a request that was carried out before.
pub(super) async fn make_terminal(server: &mut Server, want: ToMake) -> Result<Made, Refusal> {
    let mut block = opening(want.argv, want.cwd, want.env, want.restore)?;
    keeps(&mut block, want.keep, want.parent);
    block.block.notices = want.notices;
    put(server, block, want.operation, want.at).await
}

/// Without a place of its own, a new block is in the session of its parent.
fn with_its_parent(args: &SpawnArgs, at: PlaceAt, home: Option<SessionKey>) -> PlaceAt {
    match home {
        Some(session) if args.target.is_none() && args.session.is_none() => PlaceAt::NewTab {
            session,
            index: None,
            name: None,
        },
        _ => at,
    }
}

pub(super) const fn keeps(block: &mut Opening, keep: bool, parent: Option<Parent>) {
    block.block.parent = parent;
    if keep {
        block.block.on_end = OnEnd::Keep;
    }
}

pub(super) async fn put(
    server: &mut Server,
    block: Opening,
    operation: Option<wire::OperationId>,
    at: Result<PlaceAt, Refusal>,
) -> Result<Made, Refusal> {
    let applied = match at {
        Ok(at) => {
            let request = Request::open(&block, at, None);
            server.make(operation, &request).await?
        }
        Err(why) => match server.done_before(operation).await? {
            Some(done) if !done.blocks.is_empty() => done,
            _ => return Err(why),
        },
    };
    server.made(&applied).await
}

/// Where a new terminal goes: beside a block, or in a new tab.
pub(super) async fn where_to(
    server: &mut Server,
    target: Option<&str>,
    session: Option<&str>,
    split: SpawnSplit,
    ratio: f32,
) -> Result<PlaceAt, Refusal> {
    if let Some(target) = target {
        return beside(server, target, split, ratio).await;
    }
    let session = home(server, session).await?;
    Ok(PlaceAt::NewTab {
        session,
        index: None,
        name: None,
    })
}

pub(super) async fn beside(
    server: &mut Server,
    target: &str,
    split: SpawnSplit,
    ratio: f32,
) -> Result<PlaceAt, Refusal> {
    let found = server.block(target).await?;
    let block = same(&found.block.block).map_err(LinkError::from)?;
    super::place::beside(block, split, ratio)
}

/// The session for a block that is put beside nothing: the one that was named,
/// else that of the block this was typed in, else the one a person was shown
/// last, who looks there next.
pub(super) async fn home(server: &mut Server, named: Option<&str>) -> Result<SessionKey, Refusal> {
    let key = if let Some(name) = named {
        server.known_session(name).await?.session.key
    } else if let Some(own) = server.own_block().await? {
        own.session
    } else {
        let host = server.host().await?;
        shown_last(&host).map_or(host.intake, |session| session.key)
    };
    Ok(same(&key).map_err(LinkError::from)?)
}
