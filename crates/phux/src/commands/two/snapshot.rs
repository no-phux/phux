//! `phux snapshot` on a 2.0 server: the screen of a block that has one, what any other block shows, or a whole
//! session as a client draws it.

use phux_client::blocks::LinkError;
use phux_client::snapshot::ScreenState;
use phux_client::tree::Document;
use phux_protocol::v2 as wire;
use phux_protocol::v2::terminal::{GET_SCREEN, SCREEN_JSON, ScreenAsked};
use phux_record::Replayer;

use super::view::{Seen, undrawn};
use super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Two, codes};
use crate::commands::SnapshotArgs;
use crate::commands::read_kind::print_snapshot;
use crate::commands::snapshot::{ReadOpts, asked, screen_flags, show, show_rendered};

pub(super) async fn run(mut two: Two, args: SnapshotArgs) -> Done {
    if args.rendered {
        return rendered(two, &args).await;
    }
    let found = two.block_or_shown(args.session.as_deref()).await?;
    let read = ReadOpts::from(args);
    if let Some(flavor) = two.without_screen(&found).await? {
        return two.document(&found, &flavor, &read).await;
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
    let screen = two.screen(&found, &ask).await;
    let screen = screen.map_err(|why| no_agent(why, read.since_agent))?;
    Ok(show(screen, &read, two.json))
}

/// The session as a client draws it, in cells.
async fn rendered(two: Two, args: &SnapshotArgs) -> Done {
    let json = two.json;
    let (cols, rows) = (args.cols.max(1), args.rows.max(1));
    let mut film = two.film(args.session.as_deref(), (cols, rows)).await?;
    let Some(frame) = film.next().await.map_err(|why| undrawn(&why))? else {
        let message = "the session has nothing to show";
        return Err(Refusal::new(
            codes::NO_SUCH_TARGET,
            message,
            "",
            EXIT_FAILURE,
        ));
    };
    let drawn = Replayer::new(cols, rows).and_then(|mut screen| {
        screen.feed(&frame);
        screen.sample()
    });
    let undrawn = |why: String| Refusal::new(codes::CLI_ERROR, why, "", EXIT_FAILURE);
    let drawn = drawn.map_err(|why| undrawn(why.to_string()))?;
    let drawn = drawn.ok_or_else(|| undrawn("nothing was drawn".to_owned()))?;
    Ok(show_rendered(&drawn.frame, json))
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

impl Two {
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
        let read = self.link.read_block(of.block, GET_SCREEN, args.clone());
        let answer = match read.await {
            Err(why) if why.is_lost() => {
                self.again().await?;
                self.link.read_block(of.block, GET_SCREEN, args).await?
            }
            answer => answer?,
        };
        let mut screen: ScreenState = serde_json::from_slice(&answer.bytes).map_err(nonsense)?;
        screen.pane = of.alias.0;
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
