//! What terminal-browser asks of the terminal that it runs in: which tiles
//! there are, one more beside another, and text for one of them.
//!
//! It is that program's protocol 1: one request on each connection, a line of
//! JSON, and one answer. The server lends a connection that counts as the
//! program's own ([`Interpreter`]). It must never be made anew here: that one
//! would be of the server itself.

use std::collections::HashMap;
use std::error::Error;
use std::io;
use std::path::PathBuf;

use phux_client::blocks::{Asker, Link, LinkError, Sending, row, same, terminal};
use phux_client::send_keys::events_for;
use phux_client_core::blocks::{Beside, Request};
use phux_core::SessionKey;
use phux_core::block::{BlockKey, Home, PlaceAt, Share, Side, TabKey};
use phux_core::resource::TerminalLaunch;
use phux_protocol::input::InputEvent;
use phux_protocol::input::paste::{PasteEvent, PasteTrust};
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::Act;
use phux_protocol::v2::terminal::{EVENTS, events_bytes};
use phux_server::server2::Interpreter;
use phux_terminal_api::launch::TERMINAL_BROWSER_SOCKET_ENV;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::UnixStream;

/// Speaks with terminal-browser.
pub(crate) const TERMINAL_BROWSER: Interpreter = Interpreter {
    // A socket's path may not be long.
    name: "tb",
    variable: TERMINAL_BROWSER_SOCKET_ENV,
    speaks: |program, server| Box::pin(speak(program, server)),
};

const PROTOCOL: u64 = 1;

/// Longest request.
const MOST_BYTES: u64 = 256 * 1024;

const NOBODY: &str = "phux can't tell which program asks, so it does nothing for it";

/// What failed is told in its own words.
type Why = Box<dyn Error>;
type Answer = Result<Value, Why>;

#[derive(Debug, Deserialize)]
struct Asked {
    id: String,
    #[serde(flatten)]
    what: What,
    caller: Caller,
}

/// The program says its number too, which the kernel knows better.
#[derive(Debug, Deserialize)]
struct Caller {
    cwd: PathBuf,
}

/// `focusPane` is not among them: each client has a focus of its own.
#[derive(Debug, Deserialize)]
#[serde(tag = "method", content = "params", rename_all = "camelCase")]
enum What {
    Hello { protocol: u64 },
    GetCurrentPane { tty: Option<String> },
    ListPanes {},
    Neighbor { from: Named, direction: Direction },
    Split(Split),
    SendText { pane: String, text: String },
    PasteKey { pane: String },
}

const METHODS: [&str; 6] = [
    "getCurrentPane",
    "listPanes",
    "neighbor",
    "split",
    "sendText",
    "pasteKey",
];

#[derive(Debug, Deserialize)]
struct Split {
    from: Named,
    direction: Direction,
    command: Vec<String>,
    /// The part of the new one.
    size: Option<f32>,
}

#[derive(Debug, Deserialize)]
struct Named {
    id: String,
    tab: String,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Direction {
    Right,
    Left,
    Down,
    Up,
}

impl From<Direction> for Side {
    fn from(direction: Direction) -> Self {
        match direction {
            Direction::Right => Self::Right,
            Direction::Left => Self::Left,
            Direction::Down => Self::Below,
            Direction::Up => Self::Above,
        }
    }
}

/// Where the divider is, for a new tile on `side` that gets `part` of the room.
fn share(side: Side, part: f32) -> Result<Share, Why> {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "it ends at the bounds, and those are refused"
    )]
    let part = (part * f32::from(Share::WHOLE)).round() as u16;
    let part = Share::new(part);
    let part = part.map_err(|_| "the size of a split is between 0 and 1")?;
    Ok(match side {
        Side::Left | Side::Above => part,
        Side::Right | Side::Below => part.rest(),
    })
}

/// A tile on a screen of this computer.
#[derive(Debug)]
struct Tile {
    key: BlockKey,
    session: SessionKey,
    tab: TabKey,
    id: String,
    /// The process that it runs.
    pid: Option<i32>,
    command: Option<String>,
}

impl Tile {
    fn json(&self) -> Value {
        json!({ "id": self.id, "tab": self.tab.to_string() })
    }
}

async fn speak(mut program: UnixStream, server: Option<UnixStream>) -> io::Result<()> {
    let mut line = Vec::new();
    let mut words = BufReader::new((&mut program).take(MOST_BYTES));
    words.read_until(b'\n', &mut line).await?;
    if line.last() != Some(&b'\n') {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let (id, answer) = match serde_json::from_slice::<Asked>(&line) {
        Ok(asked) => (asked.id, answer(server, asked.what, asked.caller.cwd).await),
        Err(why) => {
            let asked: Value = serde_json::from_slice(&line).unwrap_or_default();
            let id = asked["id"].as_str().unwrap_or_default();
            (id.to_owned(), Err(why.into()))
        }
    };
    let mut said = match answer {
        Ok(result) => json!({ "id": id, "result": result }),
        Err(why) => json!({ "id": id, "error": { "message": why.to_string() } }),
    }
    .to_string();
    said.push('\n');
    program.write_all(said.as_bytes()).await?;
    program.shutdown().await
}

async fn answer(server: Option<UnixStream>, what: What, cwd: PathBuf) -> Answer {
    let server = server.ok_or(NOBODY)?;
    let link = Link::over(server, "terminal-browser").await?;
    // It may have ended since it was looked at.
    if *link.asker() == Asker::Unconfirmed {
        return Err(NOBODY.into());
    }
    let mut tiles = Tiles::read(link).await?;
    match what {
        What::Hello { protocol: PROTOCOL } => Ok(json!({ "name": "phux", "methods": METHODS })),
        What::Hello { .. } => Err("phux speaks protocol 1 of terminal-browser".into()),
        What::GetCurrentPane { tty } => {
            let tile = tiles.current(tty.as_deref()).await;
            Ok(json!({ "pane": tile.map(Tile::json) }))
        }
        What::ListPanes {} => {
            let ttys = ttys(&tiles.all).await;
            let panes = tiles.all.iter().map(|tile| {
                let mut pane = tile.json();
                pane["tty"] = json!(tile.pid.and_then(|pid| ttys.get(&pid)));
                pane["command"] = json!(tile.command);
                pane
            });
            Ok(json!({ "panes": panes.collect::<Vec<_>>() }))
        }
        What::Neighbor { from, direction } => tiles.neighbor(&from, direction.into()).await,
        What::Split(split) => tiles.split(split, cwd).await,
        What::SendText { pane, text } => {
            let text = PasteEvent {
                trust: PasteTrust::Trusted,
                data: text.into_bytes(),
            };
            tiles.type_in(&pane, &[InputEvent::Paste(text)]).await
        }
        What::PasteKey { pane } => tiles.type_in(&pane, &events_for(&["C-v".to_owned()])).await,
    }
}

/// All tiles, and the connection to do something with them.
struct Tiles {
    link: Link,
    all: Vec<Tile>,
}

impl Tiles {
    async fn read(mut link: Link) -> Result<Self, Why> {
        let host = link.host().await?;
        let mut all = Vec::new();
        for line in host.sessions.iter().filter(|line| line.host == host.host) {
            let session = same(&line.session.key).map_err(LinkError::from)?;
            link.watch(session).await?;
            let Some(view) = link.mirror().view() else {
                continue;
            };
            let blocks = view.blocks().filter(|block| block.home == Home::Here);
            all.extend(blocks.filter_map(|block| {
                let run = block.run.as_ref();
                let run = run.filter(|run| run.state.may_be_running());
                Some(Tile {
                    key: block.key,
                    session,
                    tab: view.tab_of(block.key)?,
                    id: format!("@{}", block.alias.0),
                    pid: run.and_then(|run| Some(run.proc.as_ref()?.pid)),
                    command: row(view, block.key).program,
                })
            }));
        }
        Ok(Self { link, all })
    }

    fn called(&self, id: &str) -> Result<&Tile, Why> {
        let tile = self.all.iter().find(|tile| tile.id == id);
        tile.ok_or_else(|| format!("there is no tile {id}").into())
    }

    /// The one that is meant, if it is still in that tab.
    fn still(&self, named: &Named) -> Result<&Tile, Why> {
        let tile = self.called(&named.id)?;
        if tile.tab.to_string() == named.tab {
            return Ok(tile);
        }
        Err(format!("{} is in another tab now", tile.id).into())
    }

    /// The one with this terminal, else the one that the program runs in. One
    /// terminal-browser draws in several and says which it means.
    async fn current(&self, tty: Option<&str>) -> Option<&Tile> {
        if let Some(tty) = tty {
            let ttys = ttys(&self.all).await;
            let has_it = |tile: &&Tile| {
                let own = tile.pid.and_then(|pid| ttys.get(&pid));
                own.is_some_and(|own| own == tty)
            };
            if let Some(tile) = self.all.iter().find(has_it) {
                return Some(tile);
            }
        }
        let Asker::Block { block: own, .. } = self.link.asker() else {
            return None;
        };
        let own: BlockKey = same(&own.block).ok()?;
        self.all.iter().find(|tile| tile.key == own)
    }

    /// The first of those on that side.
    async fn neighbor(&mut self, from: &Named, side: Side) -> Answer {
        let tile = self.still(from)?;
        let (key, session) = (tile.key, tile.session);
        self.link.watch(session).await?;
        let view = self.link.mirror().view().ok_or("it has just gone")?;
        let next = match view.beside(key, side)? {
            Beside::Nothing => None,
            Beside::One(next) => Some(next),
            Beside::Several(all) => all.first().copied(),
        };
        let next = self.all.iter().find(|tile| Some(tile.key) == next);
        Ok(json!({ "pane": next.map(Tile::json) }))
    }

    async fn split(&mut self, split: Split, cwd: PathBuf) -> Answer {
        let side = split.direction.into();
        let at = PlaceAt::Beside {
            block: self.still(&split.from)?.key,
            side,
            share: split.size.map(|size| share(side, size)).transpose()?,
        };
        if split.command.first().is_none_or(String::is_empty) {
            return Err("there is no command to run".into());
        }
        let opening = terminal(TerminalLaunch {
            argv: split.command,
            cwd: Some(cwd),
            ..TerminalLaunch::default()
        })?;
        self.link.done(&Request::open(&opening, at, None)).await?;
        Ok(json!({}))
    }

    async fn type_in(&mut self, id: &str, events: &[InputEvent]) -> Answer {
        let sending = Sending {
            operation: wire::OperationId::from_bytes(*uuid::Uuid::new_v4().as_bytes()),
            block: self.link.block(self.called(id)?.key)?,
            act: Act::Program,
            input: wire::Opaque::new(EVENTS, events_bytes(events)),
            quiet_ms: None,
            for_reader: None,
        };
        self.link.send_input(&sending).await?;
        Ok(json!({}))
    }
}

/// The terminals of the programs in these tiles, by process.
async fn ttys(tiles: &[Tile]) -> HashMap<i32, String> {
    let pids: Vec<_> = tiles.iter().filter_map(|tile| tile.pid).collect();
    let pids: Vec<_> = pids.iter().map(ToString::to_string).collect();
    let mut ps = tokio::process::Command::new("ps");
    let ps = ps.args(["-o", "pid=,tty=", "-p", &pids.join(",")]);
    // It fails when one has just ended, and tells of the others.
    let said = ps.kill_on_drop(true).output().await;
    let said = said.map_or_default(|said| said.stdout);
    let line = |line: &str| {
        let (pid, tty) = line.trim().split_once(char::is_whitespace)?;
        let tty = tty.trim();
        let is_one = !tty.starts_with('?');
        is_one.then_some((pid.parse().ok()?, format!("/dev/{tty}")))
    };
    String::from_utf8_lossy(&said)
        .lines()
        .filter_map(line)
        .collect()
}

#[cfg(test)]
mod tests {
    use bytes::BytesMut;
    use phux_protocol::v2::server::HelloOk;
    use phux_protocol::v2::{Attribution, Evidence, HostKey, InstanceId, Open, Party, ToClient};
    use phux_protocol::wire::framing::split_frame;

    use super::*;

    /// A server that lets one in and knows nobody. What it is asked after
    /// that.
    async fn knows_nobody(mut client: UnixStream) -> Result<Vec<u8>, Why> {
        let mut bytes = BytesMut::new();
        while split_frame(&mut bytes)?.is_none() {
            assert_ne!(client.read_buf(&mut bytes).await?, 0, "it hung up");
        }
        let nobody = Attribution {
            party: Open::Known(Party::Unknown),
            evidence: Open::Known(Evidence::Unconfirmed),
            label: None,
        };
        let hello = HelloOk {
            major: wire::VERSION.major,
            minor: wire::VERSION.minor,
            patch: wire::VERSION.patch,
            server: InstanceId::from_bytes([1; 16]),
            max_chunk_bytes: 1 << 16,
            compression: None,
            typed_stream: None,
            typed_resumed: None,
            host: HostKey::from_bytes([1; 16]),
            client: 1,
            you: Some(Box::new(nobody.into())),
            features: None,
            program: "0".to_owned(),
            within: None,
            may: None,
            held: None,
        };
        let mut said = BytesMut::new();
        ToClient::from(hello).encode(&mut said)?;
        client.write_all(&said).await?;
        let mut asked = Vec::new();
        client.read_to_end(&mut asked).await?;
        Ok(asked)
    }

    /// One that ended between its line and the hello.
    #[tokio::test]
    async fn nothing_is_done_for_who_is_gone() -> Result<(), Why> {
        let from = json!({ "id": "@1", "tab": "x" });
        let split = json!({ "from": from, "direction": "right", "command": ["cat"] });
        for (method, params) in [
            ("split", split),
            ("sendText", json!({ "pane": "@1", "text": "a" })),
        ] {
            let (mut program, theirs) = UnixStream::pair()?;
            let (ours, server) = UnixStream::pair()?;
            let caller = json!({ "pid": 1, "cwd": "/" });
            let line = json!({ "id": "1", "method": method, "params": params, "caller": caller });
            program.write_all(format!("{line}\n").as_bytes()).await?;
            let (asked, spoke) = tokio::join!(knows_nobody(server), speak(theirs, Some(ours)));
            spoke?;
            assert!(asked?.is_empty(), "{method}");
            let mut said = String::new();
            program.read_to_string(&mut said).await?;
            let said: Value = serde_json::from_str(&said)?;
            assert_eq!(said, json!({ "id": "1", "error": { "message": NOBODY } }));
        }
        Ok(())
    }

    #[test]
    fn the_new_tile_has_the_part_that_was_asked_for() -> Result<(), Why> {
        let quarter = Share::WHOLE / 4;
        for side in [Side::Left, Side::Above] {
            assert_eq!(share(side, 0.25)?.get(), quarter);
        }
        for side in [Side::Right, Side::Below] {
            assert_eq!(share(side, 0.25)?.get(), Share::WHOLE - quarter);
        }
        for size in [0.0, 1.0, -1.0, 2.0, f32::NAN] {
            assert!(share(Side::Left, size).is_err(), "{size}");
            assert!(share(Side::Right, size).is_err(), "{size}");
        }
        Ok(())
    }
}
