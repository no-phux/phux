//! `phux ls` on a 2.0 server.

use std::process::ExitCode;

use phux_client::blocks::{BlockRow, row, same};
use phux_core::activation::SessionLifetime;
use phux_protocol::v2 as wire;
use serde::Serialize;

use super::aim::SessionLine;
use super::{Done, LinkError, Two, not_yet, old, without};
use crate::commands::LsArgs;
use crate::commands::ls::home_relative;
use crate::human::{Table, name_cell};

/// Of `phux ls --json`. Up to 4 it is a 1.x server's
/// ([`phux_core::session_list::SessionListJson`]).
const SCHEMA_VERSION: u32 = 5;

#[derive(Debug, Serialize)]
struct Listing {
    schema_version: u32,
    sessions: Vec<SessionRow>,
    /// What is in them, whatever it is.
    blocks: Vec<BlockRow>,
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
    attached: bool,
    attached_clients: usize,
    /// How many of its blocks wait for a person.
    needs_you: u32,
    /// How many finished or asked for attention since a person looked.
    unseen: u32,
}

pub(super) async fn run(mut two: Two, args: LsArgs) -> Done {
    if args.all {
        let instead = "`phux host ls` lists the computers, and `phux ls` with the name of one \
                       what is there";
        return Err(not_yet("`--all`", instead));
    }
    let instead = "`phux ls --json` has the program of each block without it";
    without(&[("--process", args.process, instead)])?;
    let host = two.host().await?;
    let lines = match &args.session {
        Some(name) => vec![two.known_session(name).await?],
        None => in_order(&host)?,
    };
    let shown = |line: &SessionLine| {
        let shows = |client: &&_| -> bool {
            let client: &wire::Kept<wire::ClientLine> = client;
            client.session == Some(line.session.key)
        };
        host.clients.iter().filter(shows).count()
    };
    let mut sessions: Vec<_> = lines
        .iter()
        .map(|line| session_row(line, shown(line)))
        .collect::<Result<_, _>>()?;
    let with_blocks = two.json || args.detail || args.session.is_some();
    let mut blocks = Vec::new();
    if with_blocks {
        for line in &lines {
            two.watch(line).await?;
            let view = two.link.mirror().view();
            blocks.extend(view.into_iter().flat_map(|view| {
                let here = view.tabs().flat_map(|tab| tab.layout.leaves());
                let rest = view.detached().into_iter().map(|block| block.key);
                here.flat_map(|stack| stack.blocks().to_vec())
                    .chain(rest)
                    .map(|key| row(view, key))
                    .collect::<Vec<_>>()
            }));
        }
    }
    if two.json {
        return Ok(crate::output::json(&Listing {
            schema_version: SCHEMA_VERSION,
            sessions,
            blocks,
        }));
    }
    if args.session.is_none() {
        // The intake is there before anyone made a session.
        let intake = host.intake.to_string();
        sessions.retain(|session| !session.empty || session.key != intake);
    }
    if args.quiet {
        print_names(args.session.is_some(), &sessions, &blocks);
    } else {
        print_tables(args.session.is_some(), &sessions, &blocks);
        old::say(&two.socket);
    }
    Ok(ExitCode::SUCCESS)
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

fn session_row(line: &SessionLine, clients: usize) -> Result<SessionRow, LinkError> {
    let session: phux_core::block::Session = same(&line.session)?;
    Ok(SessionRow {
        name: session.name.clone(),
        key: session.key.to_string(),
        windows: session.tabs.len(),
        members: line.blocks,
        empty: line.blocks == 0,
        lifetime: session.lifetime,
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

fn print_tables(of_one: bool, sessions: &[SessionRow], blocks: &[BlockRow]) {
    if !of_one {
        let mut table = Table::new(&["SESSION", "TABS", "BLOCKS", "CLIENTS", "NEEDS YOU"]);
        for session in sessions {
            table.row([
                name_cell(&session.name),
                session.windows.to_string(),
                session.members.to_string(),
                some(session.attached_clients.to_string()),
                some(session.needs_you.to_string()),
            ]);
        }
        table.print();
    }
    if blocks.is_empty() {
        return;
    }
    let mut table = Table::new(&["BLOCK", "STATE", "RUNS", "TITLE", "FOLDER"]);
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
        table.row([
            block.at.clone().unwrap_or_default(),
            state.replace('_', " "),
            program,
            name_cell(title),
            folder,
        ]);
    }
    table.print();
}

/// A count, or nothing for none.
fn some(count: String) -> String {
    if count == "0" { String::new() } else { count }
}
