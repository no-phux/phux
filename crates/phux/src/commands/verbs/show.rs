//! `phux show`: a text, a picture or a web page as a tile.
//!
//! What is shown is read here, by whoever runs this, and sent. The server and
//! the program that has the tile are never told the name of a file.

use std::io::Read as _;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use phux_client::agent::document::V1;
use phux_client::app::ShowDocument;
use phux_client::blocks::{LinkError, same};
use phux_client::tree::DocumentInput;
use phux_client_core::blocks::{Opening, Request};
use phux_core::block::{Block, CloseTarget, FlavorRef, PlaceAt};
use phux_page::{FORMATS, HTML, HTML_ALONE, KEPT_BYTES, WRITE};
use phux_protocol::v2 as wire;
use phux_protocol::wire::frame::ErrorCode;
use phux_resource::creator::MAX_SNAPSHOT_BYTES;
use sha2::{Digest as _, Sha256};

use super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Server, codes};
use crate::commands::attach::far;
use crate::commands::ls::local_hostname;
use crate::commands::{SVG, ShowArgs, Source, format_named};

/// How often a file that is followed is looked at.
const LOOKS_EVERY: Duration = Duration::from_millis(300);
/// Which block shows a source is a value of the session under this name and a
/// digest of the source. It says no more than that they are the same.
const KEY: &str = "show.";

/// What is to be shown, and what it is called.
struct Content {
    name: String,
    given: Given,
}

enum Given {
    Address(String),
    Bytes(wire::Opaque),
}

fn refused(why: impl Into<String>, remedy: &str) -> Refusal {
    Refusal::new(codes::USAGE_ERROR, why, remedy, EXIT_USAGE)
}

/// What the bytes are: as it was said, as the file is called, or text.
fn format_of(args: &ShowArgs, path: &Path, bytes: &[u8]) -> Result<&'static str, Refusal> {
    const TYPES: &str = "`--type` is md, html, text, json, svg, png, jpg, gif or webp";
    if let Some(said) = &args.kind {
        let known = FORMATS.into_iter().chain([HTML, SVG]);
        let whole = known.into_iter().find(|format| format == said);
        let why = || format!("there is no type {}", crate::output::quoted(said));
        return (whole.or_else(|| format_named(said))).ok_or_else(|| refused(why(), TYPES));
    }
    let end = path.extension().and_then(|end| end.to_str());
    if let Some(format) = end.and_then(format_named) {
        return Ok(format);
    }
    if std::str::from_utf8(bytes).is_ok_and(|text| !text.contains('\0')) {
        return Ok("text/plain");
    }
    Err(refused(
        "this is no text, and nothing says what it is",
        TYPES,
    ))
}

/// One byte more than can be shown says that it is too large.
fn read_all(from: impl std::io::Read) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let most = MAX_SNAPSHOT_BYTES as u64 + 1;
    from.take(most).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// A page with nothing but this drawing. As a picture it runs none of its
/// scripts.
fn drawn(svg: &[u8]) -> Vec<u8> {
    const PAGE: &str = "<!doctype html><title></title><body style='margin:0'>\
        <img style='max-width:100%' src='data:image/svg+xml;base64,";
    format!("{PAGE}{}'>", STANDARD.encode(svg)).into_bytes()
}

fn read(args: &ShowArgs, source: &Source) -> Result<Content, Refusal> {
    let broken = |why: std::io::Error| {
        let why = format!("{}: {why}", crate::output::quoted(&args.what));
        Refusal::new(codes::CLI_ERROR, why, "", EXIT_FAILURE)
    };
    let (path, bytes) = match source {
        Source::Address(url) => {
            let name = args.name.clone().unwrap_or_else(|| url.clone());
            let given = Given::Address(url.clone());
            return Ok(Content { name, given });
        }
        Source::Input => (Path::new(""), read_all(std::io::stdin().lock())),
        Source::File(path) => (&**path, std::fs::File::open(path).and_then(read_all)),
    };
    let bytes = bytes.map_err(broken)?;
    if bytes.len() > MAX_SNAPSHOT_BYTES {
        let why = format!("more than {} MiB cannot be shown", MAX_SNAPSHOT_BYTES >> 20);
        return Err(refused(why, ""));
    }
    let format = format_of(args, path, &bytes)?;
    if args.network && format != HTML {
        return Err(refused("`--network` is for HTML", "leave it out"));
    }
    let (format, bytes) = if format == SVG {
        (HTML, drawn(&bytes))
    } else {
        (format, bytes)
    };
    let format = if format == HTML && !args.network {
        HTML_ALONE
    } else {
        format
    };
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned());
    let name = args.name.clone().or(name);
    Ok(Content {
        name: name.unwrap_or_else(|| "shown".to_owned()),
        given: Given::Bytes(wire::Opaque::new(format, bytes)),
    })
}

/// Which tile it is, however often it is shown. HTML with network is another
/// than without: that is settled when its browser starts.
fn key(source: &Source, content: &Content) -> String {
    let what = match source {
        Source::Input => content.name.clone(),
        Source::Address(url) => url.clone(),
        Source::File(path) => {
            let whole = std::fs::canonicalize(path).unwrap_or_else(|_| path.clone());
            whole.to_string_lossy().into_owned()
        }
    };
    let flavor = match &content.given {
        Given::Address(_) => "address",
        Given::Bytes(bytes) => match bytes.format.as_str() {
            HTML => "network",
            HTML_ALONE => "html",
            _ => "document",
        },
    };
    let digest = Sha256::digest(format!("{}\0{flavor}\0{what}", local_hostname()));
    format!("{KEY}{}", hex::encode(&digest[..16]))
}

/// The tile that is made for it.
fn opening(content: &Content) -> Result<Opening, LinkError> {
    match &content.given {
        Given::Address(url) => phux_page::opening(url),
        Given::Bytes(given) => match given.format.as_str() {
            HTML => phux_page::showing(&content.name, true),
            HTML_ALONE => phux_page::showing(&content.name, false),
            _ => phux_page::document(&content.name),
        },
    }
}

pub(super) async fn run(mut server: Server, args: ShowArgs) -> Done {
    let source = Source::read(&args.what);
    if args.follow && !matches!(source, Source::File(_)) {
        return Err(refused("`--follow` is for a file", "leave it out"));
    }
    let content = read(&args, &source)?;
    let key = key(&source, &content);
    let opening = opening(&content)?;
    let place = server.place_to_show(&args).await?;
    let known = if args.new {
        None
    } else {
        let made_by = &opening.block.made_by;
        server.shown_as(place.session, &key, made_by).await?
    };
    let is_new = known.is_none();
    let tile = match known {
        Some(tile) => tile,
        None => server.open_to_show(&opening, place.at).await?,
    };
    // An address is where a new page went already.
    if let Err(why) = server.give(&tile, &content.given, is_new).await {
        if is_new {
            server.drop_new(&tile).await;
        }
        return Err(why.into());
    }
    if is_new {
        server.remember(place.session, &key, &tile).await?;
    }
    say(&server, &tile, &content.given, is_new);
    if args.follow {
        server.follow(&args, &source, &tile, content.given).await?;
    }
    Ok(ExitCode::SUCCESS)
}

fn say(server: &Server, tile: &wire::Match, given: &Given, is_new: bool) {
    let at = far::address(&phux_protocol::ids::ResourceId::local(tile.alias.0));
    let is_kept = match given {
        Given::Address(_) => true,
        Given::Bytes(content) => content.bytes.len() <= KEPT_BYTES,
    };
    if server.json {
        let shown = ShowDocument {
            schema_version: V1,
            terminal_id: tile.alias.0,
            new: is_new,
            kept_over_restart: is_kept,
        };
        let _ = crate::output::json(&shown);
        return;
    }
    if is_new {
        created!(at, "{at} shows it");
    } else {
        created!(at, "{at} shows it anew");
    }
    if !is_kept {
        let most = KEPT_BYTES >> 20;
        eprintln!("over {most} MiB is not kept: after a restart of the server, show it again");
    }
}

/// Where a new tile goes, and the session it is in then.
struct Place {
    session: wire::SessionKey,
    at: PlaceAt,
}

impl Server {
    /// Beside the block that was named, else in the session that was, else
    /// beside the one that this was typed in.
    async fn place_to_show(&mut self, args: &ShowArgs) -> Result<Place, Refusal> {
        let beside = match (&args.target, &args.session) {
            (Some(target), _) => Some(self.block(target).await?),
            (None, Some(_)) => None,
            (None, None) => self.own_block().await?,
        };
        let Some(beside) = beside else {
            let session = super::open::home(self, args.session.as_deref()).await?;
            return Ok(Place {
                session: same(&session).map_err(LinkError::from)?,
                at: PlaceAt::NewTab {
                    session,
                    index: None,
                    name: None,
                },
            });
        };
        let block = same(&beside.block.block).map_err(LinkError::from)?;
        Ok(Place {
            session: beside.session,
            at: super::place::beside(block, args.split, args.ratio)?,
        })
    }

    /// The tile that shows it already. Others may write that value too, so it
    /// can name one that is something else.
    async fn shown_as(
        &mut self,
        session: wire::SessionKey,
        key: &str,
        made_by: &FlavorRef,
    ) -> Result<Option<wire::Match>, Refusal> {
        let made_by: wire::FlavorRef = same(made_by).map_err(LinkError::from)?;
        let at = wire::DataAt::Session(session);
        let rows = self.link.data_read(at, key, false).await?;
        let value = rows.into_iter().next().and_then(|row| row.value);
        let Some(block) = value.and_then(|value| String::from_utf8(value).ok()) else {
            return Ok(None);
        };
        match self.block(&format!("^{block}")).await {
            Err(why) if why.err.code == codes::NO_SUCH_TARGET => Ok(None),
            // One that was moved away is somebody's own now.
            Ok(tile) if tile.session != session || *tile.made_by != made_by => Ok(None),
            Ok(tile) => {
                self.wake(&tile).await?;
                Ok(Some(tile))
            }
            Err(why) => Err(why),
        }
    }

    /// Run a tile again that ended, as after a restart of the server.
    async fn wake(&mut self, tile: &wire::Match) -> Result<(), Refusal> {
        let key = self
            .block_in_view(&format!("^{}", tile.block.block))
            .await?;
        let block = self.view()?.block(key);
        let is_over = |block: &&Block| {
            let run = block.run.as_ref();
            run.is_none_or(|run| !run.state.may_be_running())
        };
        if let Some(seen) = block.filter(is_over).map(|block| block.revision) {
            self.done(&Request::run_again(key, seen, None)).await?;
        }
        self.started(tile).await.map(|_| ())
    }

    async fn remember(
        &mut self,
        session: wire::SessionKey,
        key: &str,
        tile: &wire::Match,
    ) -> Result<(), Refusal> {
        let at = wire::DataAt::Session(session);
        let block = tile.block.block.to_string();
        let wrote = self.link.data_write(at, key, Some(block.as_bytes()), None);
        match wrote.await {
            // It is shown all the same. The next time makes another tile.
            Err(LinkError::Refused(no)) if no.code == ErrorCode::PermissionDenied => Ok(()),
            wrote => Ok(wrote?),
        }
    }

    async fn open_to_show(
        &mut self,
        opening: &Opening,
        at: PlaceAt,
    ) -> Result<wire::Match, Refusal> {
        let applied = self.link.done(&Request::open(opening, at, None)).await?;
        let made = applied.blocks.first();
        let made = made.ok_or_else(|| LinkError::Nonsense("it made nothing".to_owned()))?;
        let tile = self.block(&format!("^{}", made.block.block)).await?;
        // This waits until it runs, and says why it does not.
        if let Err(mut why) = self.made(&applied).await {
            self.drop_new(&tile).await;
            why.err.message = why
                .err
                .message
                .replace(&format!(" of @{}", tile.alias.0), "");
            why.err.remedy.clear();
            return Err(why);
        }
        Ok(tile)
    }

    /// Nobody wants an empty tile. What went wrong first is what counts.
    async fn drop_new(&mut self, tile: &wire::Match) {
        if let Ok(block) = same(&tile.block.block) {
            let _ = self
                .done(&Request::close(CloseTarget::Block(block), 0))
                .await;
        }
    }

    async fn give(
        &mut self,
        to: &wire::Match,
        given: &Given,
        is_new: bool,
    ) -> Result<(), LinkError> {
        match given {
            Given::Address(_) if is_new => {}
            Given::Address(url) => {
                let url = url.clone();
                self.link
                    .act_in(to.block, &DocumentInput::Navigate { url })
                    .await?;
            }
            Given::Bytes(content) => {
                let write = self
                    .link
                    .call_block(to.block, WRITE, content.clone(), false);
                write.await?;
            }
        }
        Ok(())
    }

    /// Show the file again when it changed, until Ctrl-C or the tile is gone.
    async fn follow(
        &mut self,
        args: &ShowArgs,
        source: &Source,
        tile: &wire::Match,
        mut shown: Given,
    ) -> Result<(), Refusal> {
        let mut looks = tokio::time::interval(LOOKS_EVERY);
        loop {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => return Ok(()),
                _ = looks.tick() => {}
            }
            // An editor may take it away for a moment to put a new one there.
            let Ok(Content { given, .. }) = read(args, source) else {
                continue;
            };
            let is_same = match (&given, &shown) {
                (Given::Bytes(now), Given::Bytes(before)) => now == before,
                _ => true,
            };
            if is_same {
                continue;
            }
            match self.give(tile, &given, false).await {
                Ok(()) => shown = given,
                Err(LinkError::Refused(no)) if no.code == ErrorCode::NotFound => return Ok(()),
                Err(why) if why.is_lost() => self.again().await?,
                Err(why) => return Err(why.into()),
            }
        }
    }
}
