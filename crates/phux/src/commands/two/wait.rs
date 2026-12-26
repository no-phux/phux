//! `phux wait` and `phux run` on a 2.0 server: both read a block's screen
//! again and again.

use std::time::Duration;

use phux_client::agent_meta::{
    PANE_OCCUPANT_WAIT, PaneOccupantRecord, ShellAvailability, shell_availability, shell_check,
};
use phux_client::blocks::LinkError;
use phux_client::deadline::Deadline;
use phux_client::run::{
    RunOutcome, SUBMIT_GRACE, Submission, command_line, timed_out, watch_for_end,
};
use phux_client::send_keys::events_for;
use phux_client::snapshot::ScreenState;
use phux_client::wait::{DEFAULT_POLL_INTERVAL, MatchScope, Screens, has_semantic_marks, poll};
use phux_protocol::v2 as wire;
use phux_protocol::v2::terminal::{Detail, ScreenAsked};

use super::{Done, EXIT_USAGE, Refusal, Two, codes};
use crate::commands::duration::DurationArg;
use crate::commands::run::{patience, report, run_nonce};
use crate::commands::wait::{
    NO_MARKS_NOTE, WaitArgs as Asked, condition_for, missed, report_result,
};
use crate::commands::{RunArgs, WaitArgs};

pub(super) async fn wait(mut two: Two, args: WaitArgs) -> Done {
    let deadline = Deadline::new(
        args.timeout
            .map(|time| Duration::from_secs(time.secs_ceil())),
    );
    let target = args.session.clone();
    let found = two.block_to_read(target.as_deref()).await?;
    let target = target.unwrap_or_else(|| format!("@{}", found.alias.0));
    let scope = MatchScope {
        tail: args.tail,
        output_only: args.output_only,
    };
    let mut asked = Asked {
        session: None,
        until: args.until,
        regex: args.regex,
        idle: args.idle.map(DurationArg::millis),
        tail: args.tail,
        output_only: args.output_only,
        timeout: None,
        json: two.json,
        socket: None,
    };
    let condition = condition_for(&mut asked);
    if scope.output_only {
        let screen = two.read(&found, scope.history_request(), true).await?;
        if !has_semantic_marks(&screen) {
            info!("{NO_MARKS_NOTE}");
        }
    }
    let json = two.json;
    let result = poll(
        &condition,
        deadline,
        DEFAULT_POLL_INTERVAL,
        &scope,
        Watched { two, block: found },
    )
    .await?;
    Ok(report_result(&result, &missed(&target, &condition), json))
}

pub(super) async fn run(mut two: Two, args: RunArgs) -> Done {
    let command = args.command.join(" ");
    let deadline = Deadline::new(patience(args.timeout.map(DurationArg::secs_ceil)));
    let json = two.json;
    let ready = async {
        let found = two.block(&args.target).await?;
        two.runs_lines(&found).await?;
        let shell = if args.force {
            (None, ShellAvailability::Available)
        } else {
            two.shell_in(&found).await?
        };
        Ok::<_, Refusal>((found, shell))
    };
    let Some(ready) = deadline.run(ready).await else {
        let nothing = timed_out(
            &command,
            deadline,
            Submission::NotSent,
            ScreenState::default(),
        );
        return Ok(report(nothing, &args.target, json));
    };
    let (found, (occupant, availability)) = ready?;
    if availability != ShellAvailability::Available {
        let refused = RunOutcome::Refused {
            command,
            availability,
        };
        return Ok(report(refused, &args.target, json));
    }
    let shell = occupant.map(|one| one.foreground);
    let nonce = run_nonce();
    let line = command_line(&command, &nonce, shell.as_deref());
    // The line and its Enter are one input: all of it is there or nothing.
    let events = events_for(&[line, "Enter".to_owned()]);
    let typed = two.type_in(&found, &events, None, None);
    let Some(typed) = deadline.extended(SUBMIT_GRACE).run(typed).await else {
        let unknown = timed_out(
            &command,
            deadline,
            Submission::Partial,
            ScreenState::default(),
        );
        return Ok(report(unknown, &args.target, json));
    };
    typed?;
    let screens = Watched { two, block: found };
    let ended = watch_for_end(&command, &nonce, deadline, screens).await?;
    Ok(report(ended, &args.target, json))
}

/// A block whose screen is read again and again.
struct Watched {
    two: Two,
    block: wire::Match,
}

impl Screens for Watched {
    type Error = Refusal;

    async fn read(&mut self, history: Option<u32>, cells: bool) -> Result<ScreenState, Refusal> {
        self.two.read(&self.block, history, cells).await
    }
}

impl Two {
    /// Refuse to run a line in what has no screen of text.
    pub(super) async fn runs_lines(&mut self, of: &wire::Match) -> Result<(), Refusal> {
        if self.without_screen(of).await?.is_none() {
            return Ok(());
        }
        let at = of.alias.0;
        let message = format!("@{at} has no screen of text, so nothing can be run in it");
        let remedy = "name a terminal; `phux ls --json` says of what kind each block is";
        Err(Refusal::new(
            codes::USAGE_ERROR,
            message,
            remedy,
            EXIT_USAGE,
        ))
    }

    async fn read(
        &mut self,
        of: &wire::Match,
        scrollback: Option<u32>,
        cells: bool,
    ) -> Result<ScreenState, Refusal> {
        let ask = ScreenAsked {
            scrollback,
            cells,
            format: 0,
        };
        self.screen(of, &ask).await
    }

    /// What runs in front in a terminal, and whether that is its own shell at
    /// a prompt. A block that says nothing of it is not known to be one.
    pub(super) async fn shell_in(
        &mut self,
        of: &wire::Match,
    ) -> Result<(Option<PaneOccupantRecord>, ShellAvailability), Refusal> {
        // What just ended is still said to run for a moment, and what just
        // started says nothing yet.
        let until = Deadline::new(Some(PANE_OCCUPANT_WAIT));
        let mut occupant = self.occupant(of).await?;
        while !occupant.as_ref().is_some_and(|one| one.is_pane_shell) && !until.expired() {
            tokio::time::sleep(DEFAULT_POLL_INTERVAL).await;
            occupant = self.occupant(of).await?;
        }
        let screen = self.read(of, None, true).await?;
        let availability = shell_availability(occupant.as_ref(), shell_check(&screen));
        Ok((occupant, availability))
    }

    async fn occupant(
        &mut self,
        of: &wire::Match,
    ) -> Result<Option<PaneOccupantRecord>, LinkError> {
        let blocks = self.link.blocks_of(of.session).await?;
        let block = blocks.iter().find(|view| view.block.key == of.block.block);
        let detail = block
            .and_then(|view| view.status.as_ref()?.detail.as_ref())
            .and_then(|detail| serde_json::from_value::<Detail>(detail.clone()).ok());
        Ok(detail
            .and_then(|detail| detail.occupant)
            .map(|one| PaneOccupantRecord {
                foreground: one.foreground,
                is_pane_shell: one.is_pane_shell,
                background: one.background,
                password: one.password,
                line_mode: one.line_mode,
                icon: one.icon,
            }))
    }
}
