//! `phux wait` and `phux run`: both read a block's screen
//! again and again.

use std::time::Duration;

use phux_client::agent_meta::{
    PANE_OCCUPANT_WAIT, PaneOccupantRecord, ShellAvailability, shell_availability, shell_check,
};
use phux_client::blocks::{LinkError, same};
use phux_client::deadline::Deadline;
use phux_client::run::{
    RunOutcome, SUBMIT_GRACE, Submission, command_line, ended_its_shell, timed_out, watch_for_end,
};
use phux_client::send_keys::events_for;
use phux_client::snapshot::ScreenState;
use phux_client::wait::{DEFAULT_POLL_INTERVAL, MatchScope, Screens, has_semantic_marks, poll};
use phux_core::block::{BlockKey, RunId};
use phux_protocol::v2 as wire;
use phux_protocol::v2::terminal::{Detail, ScreenAsked};

use super::asks::at_of;
use super::refusals::has_ended;
use super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Server, codes};
use crate::commands::attach::far::as_written;
use crate::commands::duration::DurationArg;
use crate::commands::run::{patience, report, run_nonce};
use crate::commands::wait::{NO_MARKS_NOTE, condition_for, missed, report_result};
use crate::commands::{RunArgs, WaitArgs};

pub(super) async fn wait(mut server: Server, args: WaitArgs) -> Done {
    let deadline = Deadline::new(
        args.timeout
            .map(|time| Duration::from_secs(time.secs_ceil())),
    );
    let target = args.session.clone();
    let found = server.block_to_read(target.as_deref()).await?;
    let target = target.map_or_else(|| at_of(found.alias.0), |target| as_written(&target));
    let scope = MatchScope {
        tail: args.tail,
        output_only: args.output_only,
    };
    let idle = args.idle.map(DurationArg::millis);
    let condition = condition_for(args.until, args.regex, idle);
    if scope.output_only {
        let screen = server.read(&found, scope.history_request(), true).await?;
        if !has_semantic_marks(&screen) {
            info!("{NO_MARKS_NOTE}");
        }
    }
    let json = server.json;
    server.waits = true;
    let result = poll(
        &condition,
        deadline,
        DEFAULT_POLL_INTERVAL,
        &scope,
        Watched {
            server,
            block: found,
        },
    )
    .await?;
    Ok(report_result(&result, &missed(&target, &condition), json))
}

pub(super) async fn run(mut server: Server, args: RunArgs) -> Done {
    let command = args.command.join(" ");
    let target = as_written(&args.target);
    let deadline = Deadline::new(patience(args.timeout.map(DurationArg::secs_ceil)));
    let json = server.json;
    let ready = async {
        let found = server.block(&args.target).await?;
        server.runs_lines(&found).await?;
        let key = same(&found.block.block).map_err(LinkError::from)?;
        let session = same(&found.session).map_err(LinkError::from)?;
        // The records say how the shell ends, if the command ends it. Whoever
        // may not read them can still run it.
        match server.link.watch(session).await {
            Ok(()) | Err(LinkError::Refused(_)) => {}
            Err(why) => return Err(why.into()),
        }
        if server.ended(key).is_some() {
            return Err(has_ended(&target));
        }
        let shell = if args.force {
            (None, ShellAvailability::Available)
        } else {
            server.shell_in(&found).await?
        };
        Ok::<_, Refusal>((found, key, shell))
    };
    let Some(ready) = deadline.run(ready).await else {
        let nothing = timed_out(
            &command,
            deadline,
            Submission::NotSent,
            ScreenState::default(),
        );
        return Ok(report(nothing, &target, json));
    };
    let (found, key, (occupant, availability)) = ready?;
    if availability != ShellAvailability::Available {
        let refused = RunOutcome::Refused {
            command,
            availability,
        };
        return Ok(report(refused, &target, json));
    }
    let shell = occupant.map(|one| one.foreground);
    let nonce = run_nonce();
    let line = command_line(&command, &nonce, shell.as_deref());
    // The line and its Enter are one input: all of it is there or nothing.
    let events = events_for(&[line, "Enter".to_owned()]);
    let typed = server.type_in(&found, &events, None, None);
    let Some(typed) = deadline.extended(SUBMIT_GRACE).run(typed).await else {
        let unknown = timed_out(
            &command,
            deadline,
            Submission::Partial,
            ScreenState::default(),
        );
        return Ok(report(unknown, &target, json));
    };
    typed?;
    server.waits = true;
    let mut shell = Shell {
        run: server.run_in(&found),
        server,
        block: found,
        key,
        over: false,
        last: ScreenState::default(),
    };
    let ended = match watch_for_end(&command, &nonce, deadline, &mut shell).await {
        Err(_) if shell.is_replaced() => return Err(replaced(&target, &command)),
        Err(_) if shell.over => {
            // With `--force` it may have run in another shell than the block's.
            let code = if args.force {
                None
            } else {
                shell.server.status(key).await
            };
            let code = code.ok_or_else(|| shell_ended(&target, &command))?;
            ended_its_shell(&command, &nonce, deadline, code, &shell.last)
        }
        ended => ended?,
    };
    Ok(report(ended, &target, json))
}

/// The shell went away under a command, and nothing says how that ended.
fn shell_ended(target: &str, command: &str) -> Refusal {
    let message = format!(
        "the shell in '{target}' ended while '{command}' ran, so its exit code is not known"
    );
    let remedy = "a command that calls `exit` keeps the shell when it is in parentheses, \
                  as in `phux run TARGET \"(exit 3)\"`";
    Refusal::new(codes::OUTCOME_UNKNOWN, message, remedy, EXIT_FAILURE)
}

/// Another shell is there now, which knows nothing of the command.
fn replaced(target: &str, command: &str) -> Refusal {
    let message = format!(
        "the shell in '{target}' was replaced while '{command}' ran, so its exit code is not known"
    );
    let remedy = "a restart of the phux server there ends what runs in it; look at how far it \
                  got before you run it again";
    Refusal::new(codes::OUTCOME_UNKNOWN, message, remedy, EXIT_FAILURE)
}

/// The shell that a command was typed in, until one of the two ends.
struct Shell {
    server: Server,
    block: wire::Match,
    key: BlockKey,
    run: Option<RunId>,
    /// It has ended, and the last read was of after that.
    over: bool,
    last: ScreenState,
}

impl Shell {
    fn is_replaced(&self) -> bool {
        self.server.is_after(&self.block, self.run)
    }

    fn is_over(&self) -> bool {
        self.is_replaced() || self.server.ended(self.key).is_some()
    }
}

impl Screens for &mut Shell {
    type Error = Refusal;

    async fn read(&mut self, history: Option<u32>, cells: bool) -> Result<ScreenState, Refusal> {
        // A block that is kept still has its screen, which says nothing new.
        if self.over && history.is_none() {
            return Err(shell_ended(&at_of(self.block.alias.0), "a command"));
        }
        let over = self.is_over();
        let read = self.server.read(&self.block, history, cells).await;
        self.over = match &read {
            Ok(_) => over,
            Err(why) => self.is_over() || why.err.code == codes::NO_SUCH_TARGET,
        };
        let screen = read?;
        self.last = screen.clone();
        Ok(screen)
    }
}

/// A block whose screen is read again and again.
struct Watched {
    server: Server,
    block: wire::Match,
}

impl Screens for Watched {
    type Error = Refusal;

    async fn read(&mut self, history: Option<u32>, cells: bool) -> Result<ScreenState, Refusal> {
        self.server.read(&self.block, history, cells).await
    }
}

impl Server {
    /// Refuse to run a line in what has no screen of text.
    pub(super) async fn runs_lines(&mut self, of: &wire::Match) -> Result<(), Refusal> {
        if self.without_screen(of).await?.is_none() {
            return Ok(());
        }
        let at = at_of(of.alias.0);
        let message = format!("{at} has no screen of text, so nothing can be run in it");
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
