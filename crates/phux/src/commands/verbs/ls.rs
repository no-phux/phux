//! `phux ls`.

use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use phux_client::blocks::{BlockRow, RowPlace, heard as heard_word, same};
use phux_client::org::KeyNames;
use phux_core::ResourceKey;
use phux_core::activation::SessionLifetime;
use phux_protocol::v2 as wire;
use phux_protocol::v2::host::{COMPUTERS, Computer};
use phux_protocol::wire::frame::ErrorCode;
use serde::Serialize;
use serde_json::json;

use super::aim::{SessionLine, row_from_here};
use super::{Done, EXIT_FAILURE, LinkError, Refusal, Server, codes, connect, old, without};
use crate::commands::LsArgs;
use crate::commands::attach::far::{Ends, Far, Takes, why_alone};
use crate::commands::ls::home_relative;
use crate::commands::remote::load_registry;
use crate::human::{Table, name_cell, printable};

/// How long `--all` waits for a computer that was added.
const WITHIN: Duration = Duration::from_secs(3);

/// Of `phux ls --json`. Up to 4 it is a 1.x server's
/// ([`phux_core::session_list::SessionListJson`]).
pub(crate) const SCHEMA_VERSION: u32 = 5;

#[derive(Debug, Serialize)]
struct Listing {
    schema_version: u32,
    sessions: Vec<SessionRow>,
    /// What is in them, whatever it is.
    blocks: Vec<BlockRow>,
    /// The computers that are linked here, unless one session is asked for.
    computers: Vec<ComputerRow>,
}

/// A linked computer, or with `--all` one that was added. The names are those of
/// `phux ls --all` on 1.x.
#[derive(Debug, Serialize)]
struct ComputerRow {
    name: String,
    reachable: bool,
    /// Why it is not.
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    sessions: Vec<SessionRow>,
}

/// A session. The names are those of a 1.x server where the fact is the same.
#[derive(Debug, Serialize)]
struct SessionRow {
    name: String,
    key: String,
    windows: usize,
    members: u32,
    empty: bool,
    lifetime: SessionLifetime,
    /// What `phux project link` put it under.
    project_link: Option<String>,
    attached: bool,
    attached_clients: usize,
    /// What a person hears of a block that is made in it.
    notices: &'static str,
    /// How many of its blocks wait for a person.
    needs_you: u32,
    /// How many finished or asked for attention since a person looked.
    unseen: u32,
}

pub(super) async fn run(mut server: Server, args: LsArgs) -> Done {
    let instead = "`phux ls --json` has the program of each block without it";
    without(&[("--process", args.process, instead)])?;
    let host = server.host().await?;
    let lines = match &args.session {
        Some(name) => vec![server.known_session(name).await?],
        None => in_order(&host)?,
    };
    let mut sessions = session_rows(&host, &lines)?;
    let with_blocks = server.json || args.detail || args.session.is_some();
    let blocks = if with_blocks {
        blocks_in(&mut server, &lines).await?
    } else {
        Vec::new()
    };
    let mut computers = Vec::new();
    if args.session.is_none() && !args.quiet {
        computers = elsewhere(&mut server).await?;
        if args.all {
            computers.extend(added(&computers).await?);
        }
    }
    if server.json {
        return Ok(crate::output::json(&Listing {
            schema_version: SCHEMA_VERSION,
            sessions,
            blocks,
            computers,
        }));
    }
    if args.session.is_none() {
        leave_out_empty_intake(&mut sessions, &host);
    }
    if args.quiet {
        print_names(args.session.is_some(), &sessions, &blocks);
    } else {
        let shown = Shown {
            of_one: args.session.is_some(),
            detail: args.detail,
        };
        print_tables(shown, &sessions, &computers, &blocks);
        old::say(&server.socket);
    }
    Ok(ExitCode::SUCCESS)
}

async fn blocks_in(server: &mut Server, lines: &[SessionLine]) -> Result<Vec<BlockRow>, Refusal> {
    let mut blocks = Vec::new();
    for line in lines {
        server.watch(line).await?;
        let view = server.link.mirror().view();
        blocks.extend(view.into_iter().flat_map(|view| {
            let here = view.tabs().flat_map(|tab| tab.layout.leaves());
            let rest = view.detached().into_iter().map(|block| block.key);
            here.flat_map(|stack| stack.blocks().to_vec())
                .chain(rest)
                .map(|key| row_from_here(view, key))
                .collect::<Vec<_>>()
        }));
    }
    Ok(blocks)
}

/// What a command on the server on `socket` can be aimed at, for the shell to
/// complete, and what each is: its sessions and what is in them.
pub(crate) async fn targets(socket: &Path) -> Result<Vec<(String, String)>, Refusal> {
    let mut server = Server {
        link: connect(socket).await?,
        json: false,
        socket: socket.to_owned(),
    };
    let host = server.host().await?;
    let lines = in_order(&host)?;
    let mut sessions = session_rows(&host, &lines)?;
    leave_out_empty_intake(&mut sessions, &host);
    let sessions = sessions.into_iter();
    let mut found: Vec<_> = sessions
        .map(|session| (session.name, "session".to_owned()))
        .collect();
    let blocks = blocks_in(&mut server, &lines).await?.into_iter();
    found.extend(blocks.filter_map(|block| Some((block.at?, printable(&block.title)))));
    Ok(found)
}

/// This host's sessions as every client lists them, with the intake last.
pub(super) fn in_order(host: &wire::HostView) -> Result<Vec<SessionLine>, LinkError> {
    let mut ranked = Vec::new();
    for line in host.sessions.iter().filter(|line| line.host == host.host) {
        let session: phux_core::block::Session = same(&line.session)?;
        let is_intake = line.session.key == host.intake;
        ranked.push(((is_intake, session.standing()), line));
    }
    ranked.sort_by_key(|(standing, _)| *standing);
    Ok(ranked.into_iter().map(|(_, line)| line.clone()).collect())
}

fn session_rows(
    host: &wire::HostView,
    lines: &[SessionLine],
) -> Result<Vec<SessionRow>, LinkError> {
    let shown = |line: &SessionLine| {
        let shown = host.clients.iter().map(|client| client.session);
        shown.filter(|at| *at == Some(line.session.key)).count()
    };
    let rows = lines.iter().map(|line| session_row(line, shown(line)));
    rows.collect()
}

/// It is there before anyone made a session.
fn leave_out_empty_intake(sessions: &mut Vec<SessionRow>, host: &wire::HostView) {
    let intake = host.intake.to_string();
    sessions.retain(|session| !session.empty || session.key != intake);
}

/// What runs on the linked computers.
async fn elsewhere(server: &mut Server) -> Result<Vec<ComputerRow>, Refusal> {
    let list = match server.link.read_host(COMPUTERS, &json!({})).await {
        Ok(list) => list,
        // A guest sees only this computer, and an older server lists no other.
        Err(LinkError::Refused(no))
            if matches!(no.code, ErrorCode::PermissionDenied | ErrorCode::NotFound) =>
        {
            return Ok(Vec::new());
        }
        Err(LinkError::Refused(no)) => {
            warn!("the linked computers are not listed: {}", no.message);
            return Ok(Vec::new());
        }
        Err(why) => return Err(why.into()),
    };
    let list: Vec<Computer> =
        serde_json::from_value(list).map_err(|why| LinkError::Nonsense(why.to_string()))?;
    let rows = list.into_iter().map(ComputerRow::of);
    Ok(rows.collect::<Result<_, _>>()?)
}

impl ComputerRow {
    fn of(one: Computer) -> Result<Self, LinkError> {
        let mut sessions = Vec::new();
        if let Some(view) = &one.view {
            sessions = session_rows(view, &in_order(view)?)?;
            leave_out_empty_intake(&mut sessions, view);
        }
        Ok(Self {
            name: one.name,
            reachable: one.view.is_some(),
            error: one.why,
            sessions,
        })
    }
}

/// What runs on the computers that a person added. All are asked at once, and
/// one that is away takes [`WITHIN`]. One that is linked too is listed already.
async fn added(linked: &[ComputerRow]) -> Result<Vec<ComputerRow>, Refusal> {
    let known = load_registry().map_err(|why| {
        let message = format!("could not read which computers were added: {why}");
        let remedy = "fix the config (`phux config check`), then retry";
        Refusal::new(codes::REMOTE_UNRESOLVED, message, remedy, EXIT_FAILURE)
    })?;
    let known = known.into_iter().map(|one| one.name);
    let known = known.filter(|name| linked.iter().all(|one| one.name != *name));
    let asked: Vec<_> = known.map(|name| tokio::spawn(there(name))).collect();
    let mut rows = Vec::new();
    for one in asked {
        let one = one
            .await
            .map_err(|why| LinkError::Nonsense(why.to_string()))?;
        rows.push(ComputerRow::of(one)?);
    }
    Ok(rows)
}

async fn there(name: String) -> Computer {
    let view = async {
        let of = name.clone();
        let way = move || Far::open(&of, Takes::Nothing, Ends::OnEvery);
        let way = tokio::task::spawn_blocking(way).await;
        let way = way.map_err(|why| LinkError::Nonsense(why.to_string()))??;
        let mut link = connect(way.socket()).await?;
        Ok::<_, Refusal>(link.host().await?)
    };
    let (view, why) = match tokio::time::timeout(WITHIN, view).await {
        Ok(Ok(view)) => (Some(view), None),
        Ok(Err(no)) if no.err.code == codes::UNSUPPORTED_SERVER => {
            (None, Some(format!("{}: {}", no.err.message, no.err.remedy)))
        }
        Ok(Err(no)) => (None, Some(why_alone(&name, no.err.message))),
        Err(_) => (
            None,
            Some(format!("it did not answer within {} s", WITHIN.as_secs())),
        ),
    };
    Computer { name, view, why }
}

fn session_row(line: &SessionLine, clients: usize) -> Result<SessionRow, LinkError> {
    let session: phux_core::block::Session = same(&line.session)?;
    Ok(SessionRow {
        name: session.name.clone(),
        key: session.key.to_string(),
        windows: session.tabs.len(),
        members: line.blocks,
        empty: line.blocks == 0,
        lifetime: session.lifetime,
        project_link: session.attrs.project_link.clone(),
        notices: heard_word(&session.notices),
        attached: clients > 0,
        attached_clients: clients,
        needs_you: line.needs_you,
        unseen: line.unseen,
    })
}

fn print_names(of_one: bool, sessions: &[SessionRow], blocks: &[BlockRow]) {
    if of_one {
        for at in blocks.iter().filter_map(|block| block.at.as_ref()) {
            outln!("{at}");
        }
        return;
    }
    for session in sessions {
        outln!("{}", session.name);
    }
}

/// What the tables have in them.
#[derive(Clone, Copy)]
struct Shown {
    /// One session was asked for, so there is no table of sessions.
    of_one: bool,
    /// `--detail`: keys, tabs and lifetimes too.
    detail: bool,
}

/// The shortest names of all keys that `--detail` prints, as other commands
/// take them.
fn key_names(sessions: &[SessionRow], computers: &[ComputerRow], blocks: &[BlockRow]) -> KeyNames {
    let far = computers.iter().flat_map(|computer| &computer.sessions);
    let sessions = sessions.iter().chain(far).map(|session| &session.key);
    let blocks = blocks
        .iter()
        .flat_map(|block| [Some(&block.id), tab_of(block)]);
    let keys = sessions.chain(blocks.flatten());
    KeyNames::new(keys.filter_map(|key| bytes_of(key)))
}

fn bytes_of(key: &str) -> Option<[u8; 16]> {
    let key: ResourceKey = key.parse().ok()?;
    Some(*key.as_bytes())
}

const fn tab_of(block: &BlockRow) -> Option<&String> {
    match &block.place {
        Some(RowPlace::Tab { tab, .. }) => Some(tab),
        _ => None,
    }
}

fn print_tables(
    shown: Shown,
    sessions: &[SessionRow],
    computers: &[ComputerRow],
    blocks: &[BlockRow],
) {
    let names = shown.detail.then(|| key_names(sessions, computers, blocks));
    let short = |key: &str| {
        let names = names.as_ref()?;
        Some(bytes_of(key).map_or_else(|| key.to_owned(), |key| names.display(key)))
    };
    if !shown.of_one {
        let mut headers = vec!["SESSION", "TABS", "BLOCKS", "CLIENTS", "NEEDS YOU"];
        if shown.detail {
            headers.extend(["KEY", "LIFETIME"]);
        }
        let mut table = Table::new(&headers);
        let cells = |session: &SessionRow, name: String| {
            let more = short(&session.key).map(|key| [key, session.lifetime.as_str().to_owned()]);
            let cells = cells(session, name).into_iter();
            cells.chain(more.into_iter().flatten()).collect::<Vec<_>>()
        };
        for session in sessions {
            table.row(cells(session, name_cell(&session.name)));
        }
        for computer in computers {
            let name = name_cell(&computer.name);
            // As every other command names them.
            for session in &computer.sessions {
                table.row(cells(
                    session,
                    format!("{name}/{}", name_cell(&session.name)),
                ));
            }
            if let Some(why) = &computer.error {
                table.line(format!("{name} can't be listed: {}", printable(why)));
            } else if computer.sessions.is_empty() {
                table.line(format!("{name} has no sessions"));
            }
        }
        table.print();
    }
    if blocks.is_empty() {
        return;
    }
    let mut headers = vec!["BLOCK", "STATE", "RUNS", "TITLE", "FOLDER"];
    if shown.detail {
        headers.extend(["KEY", "TAB"]);
    }
    let mut table = Table::new(&headers);
    for block in blocks {
        let state = block.activity.unwrap_or(block.state);
        // Its kind is no title, where what runs is there to see.
        let is_kind = block.name.is_none() && Some(&block.title) == block.flavor.as_ref();
        let title = if is_kind && block.program.is_some() {
            ""
        } else {
            &block.title
        };
        let program = block.program.as_deref().map_or_default(name_cell);
        let folder = block.directory.as_deref().map_or_default(home_relative);
        let mut cells = vec![
            block.at.clone().unwrap_or_default(),
            placed(heard(state, block.notices), block.place.as_ref()),
            program,
            name_cell(title),
            folder,
        ];
        if let Some(key) = short(&block.id) {
            let tab = tab_of(block).and_then(|tab| short(tab));
            cells.extend([key, tab.unwrap_or_default()]);
        }
        table.row(cells);
    }
    table.print();
}

/// Its state, and that it is silent where someone made it so.
fn heard(state: &str, notices: &str) -> String {
    let state = state.replace('_', " ");
    match notices {
        "on" => state,
        "off" => format!("{state}, muted"),
        how => format!("{state}, {}", how.replace('_', " ")),
    }
}

/// That someone took it off the screen, while it runs on.
fn placed(state: String, place: Option<&RowPlace>) -> String {
    match place {
        Some(RowPlace::Detached { reason, .. }) if reason == "hidden" => format!("{state}, hidden"),
        _ => state,
    }
}

fn cells(session: &SessionRow, name: String) -> [String; 5] {
    [
        name,
        session.windows.to_string(),
        session.members.to_string(),
        some(session.attached_clients.to_string()),
        some(session.needs_you.to_string()),
    ]
}

/// A count, or nothing for none.
fn some(count: String) -> String {
    if count == "0" { String::new() } else { count }
}
