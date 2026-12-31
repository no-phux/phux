//! `phux snapshot`: the screen of a block that has one, what any other block shows, or a whole
//! session in one picture.

use std::process::ExitCode;
use std::time::Instant;

use phux_client::blocks::LinkError;
use phux_client::snapshot::{RenderedFrame, ScreenState};
use phux_client::tree::Document;
use phux_protocol::v2 as wire;
use phux_protocol::v2::terminal::{GET_SCREEN, SCREEN_JSON, ScreenAsked};

use super::asks::at_of;
use super::view::Seen;
use super::{BACK_WITHIN, Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Server, codes};
use crate::commands::SnapshotArgs;
use crate::commands::read_kind::print_snapshot;
use crate::commands::snapshot::{ReadOpts, asked, screen_flags, show};

pub(super) async fn run(mut server: Server, args: SnapshotArgs) -> Done {
    if args.rendered {
        return rendered(server, &args).await;
    }
    let found = server.block_to_read(args.session.as_deref()).await?;
    let read = ReadOpts::from(args);
    if let Some(flavor) = server.without_screen(&found).await? {
        return server.document(&found, &flavor, &read).await;
    }
    if read.out.is_some() {
        return Err(misused(
            format!(
                "`--out` writes a document's content to a file, and @{} is a terminal",
                found.alias.0
            ),
            "drop `--out`; a terminal's screen prints on stdout",
        ));
    }
    let (scrollback, format) = asked(&read);
    let ask = ScreenAsked {
        scrollback,
        cells: read.cells,
        format,
    };
    let screen = server.screen(&found, &ask).await;
    let screen = screen.map_err(|why| no_agent(why, read.since_agent))?;
    Ok(show(screen, &read, server.json))
}

/// The session in one picture, in cells.
async fn rendered(server: Server, args: &SnapshotArgs) -> Done {
    let json = server.json;
    let mut film = server
        .film(args.session.as_deref(), (args.cols, args.rows))
        .await?;
    if film.next().await?.is_none() {
        let message = "the session has nothing to show";
        return Err(Refusal::new(
            codes::NO_SUCH_TARGET,
            message,
            "",
            EXIT_FAILURE,
        ));
    }
    let frame = film.frame();
    if json {
        return Ok(crate::output::json(frame));
    }
    // Like the plain read: the box and footer are for a person.
    if std::io::IsTerminal::is_terminal(&std::io::stdout()) {
        print_box(frame);
    } else {
        for line in rows(frame) {
            outln!("{}", line.trim_end());
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// The right half of a wide letter is empty, so a row is as wide as the frame.
fn rows(frame: &RenderedFrame) -> impl Iterator<Item = String> + '_ {
    let cells = move |row| (0..frame.cols).filter_map(move |col| frame.cell(row, col));
    (0..frame.rows).map(move |row| cells(row).map(|cell| cell.grapheme.as_str()).collect())
}

fn print_box(frame: &RenderedFrame) {
    let bar = "─".repeat(usize::from(frame.cols));
    outln!("┌{bar}┐");
    for line in rows(frame) {
        outln!("│{line}│");
    }
    outln!("└{bar}┘");
    let cursor = frame.cursor.as_ref();
    let cursor = cursor.map_or_else(|| "none".to_owned(), |at| format!("{},{}", at.x, at.y));
    outln!("{}x{} cursor={cursor}", frame.cols, frame.rows);
}

fn misused(message: String, remedy: impl Into<String>) -> Refusal {
    Refusal::new(codes::USAGE_ERROR, message, remedy, EXIT_USAGE)
}

/// Why there is nothing since the agent started, as 1.x says it.
fn no_agent(why: Refusal, since_agent: bool) -> Refusal {
    if !since_agent || why.err.code != codes::CLI_ERROR {
        return why;
    }
    let remedy = "read the pane without --since-agent only if what it printed before \
                  the agent is safe to see";
    Refusal::new(codes::NO_AGENT_RECORD, why.err.message, remedy, EXIT_USAGE)
}

impl Server {
    /// The flavor of a block that has no screen of text.
    pub(super) async fn without_screen(
        &mut self,
        of: &wire::Match,
    ) -> Result<Option<wire::Kept<wire::Flavor>>, Refusal> {
        let has_screen =
            |flavor: &wire::Flavor| flavor.methods.iter().any(|m| m.name == GET_SCREEN);
        let flavor = self.declared(of).await?;
        Ok(flavor.filter(|flavor| !has_screen(flavor)))
    }

    /// What a block shows as text, from any block that can say it.
    pub(super) async fn screen(
        &mut self,
        of: &wire::Match,
        ask: &ScreenAsked,
    ) -> Result<ScreenState, Refusal> {
        let nonsense = |why: serde_json::Error| LinkError::Nonsense(why.to_string());
        let args = serde_json::to_vec(ask).map_err(nonsense)?;
        let args = wire::Opaque::new(SCREEN_JSON, args);
        let until = Instant::now() + BACK_WITHIN;
        let answer = loop {
            let read = self.link.read_block(of.block, GET_SCREEN, args.clone());
            match read.await {
                // Each server that answers may be replaced before it has.
                Err(why) if why.is_lost() && Instant::now() < until => self.again().await?,
                answer => break answer?,
            }
        };
        let mut screen: ScreenState = serde_json::from_slice(&answer.bytes).map_err(nonsense)?;
        screen.pane = of.alias.0;
        screen.at = Some(at_of(of.alias.0));
        Ok(screen)
    }

    /// The newest of what a block without a screen shows, in the format it
    /// likes best. Text is printed, and the rest is for a file.
    async fn document(&mut self, of: &wire::Match, flavor: &wire::Flavor, read: &ReadOpts) -> Done {
        let (at, kind) = (of.alias.0, &flavor.name);
        if let Some((flag, _)) = screen_flags(read).iter().find(|(_, given)| *given) {
            return Err(misused(
                format!("`{flag}` applies to a terminal only, and @{at} is a {kind}"),
                format!("drop `{flag}`, or name a terminal"),
            ));
        }
        let mut outputs = flavor.outputs.iter();
        let output =
            outputs.find(|output| output.delivery.known() == Some(&wire::Delivery::Snapshot));
        let Some(output) = output else {
            return Err(Refusal::new(
                codes::WRONG_RESOURCE_KIND,
                format!("@{at} is a {kind}, which shows nothing that can be read at once"),
                "`phux ls --json` lists what kind each block is",
                EXIT_USAGE,
            ));
        };
        let mut view = self.look(of, &output.name, output.formats.clone()).await?;
        let picture = loop {
            match view.next(&mut self.link).await? {
                Seen::Picture(picture) => break picture,
                Seen::Output(_) => {}
                Seen::Ended(_) => {
                    let message = format!("@{at} ended before it showed anything");
                    return Err(Refusal::new(
                        codes::NO_SUCH_TARGET,
                        message,
                        "",
                        EXIT_FAILURE,
                    ));
                }
            }
        };
        let document = Document {
            seq: picture.after,
            bytes: picture.bytes,
            content_type: Some(picture.format),
        };
        Ok(print_snapshot(self.json, read.out.as_deref(), &document))
    }
}
