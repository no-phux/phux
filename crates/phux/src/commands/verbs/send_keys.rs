//! `phux send-keys`.

use std::time::Duration;

use phux_client::blocks::{LinkError, Sending, same};
use phux_client::send_keys::{DEFAULT_QUIET_TIMEOUT, SentDocument, events_for};
use phux_core::block::RunId;
use phux_protocol::input::InputEvent;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::Act;
use phux_protocol::v2::terminal::{EVENTS, events_bytes};
use tokio::time::{Instant, timeout_at};

use super::agents::{read_all, watched};
use super::refusals::is_unknown;
use super::{Done, Refusal, Server, codes};
use crate::commands::SendKeysArgs;
use crate::commands::attach::far::from_here;
use crate::commands::duration::DurationArg;
use crate::commands::send_keys::{check_send_keys, key_spec_refusal, report_receipt, retry};
use crate::exit_codes::{EXIT_FAILURE, EXIT_USAGE, EXIT_WAIT_TIMEOUT};

/// How often it is looked whether nobody types any more.
const LOOK: Duration = Duration::from_millis(200);

/// Only while nobody has typed for the first, and for how long that is waited
/// for.
pub(super) type Quiet = (Duration, Duration);

pub(super) async fn run(mut server: Server, args: SendKeysArgs) -> Done {
    check_send_keys(&args.keys).map_err(|why| key_spec_refusal(&why))?;
    let quiet = quiet(args.when_quiet, args.timeout);
    let found = server.tagged(&args.target).await?;
    let mut events = 0;
    for (at, one) in found.iter().enumerate() {
        let sent = server.keys_in(one, &args.keys, quiet).await;
        events = events.max(sent.map_err(|why| after(&found[..at], why))?);
    }
    let panes: Vec<_> = found.iter().map(|one| from_here(one.alias.0)).collect();
    Ok(report_receipt(
        server.json,
        &SentDocument::new(&panes, events),
    ))
}

/// Why the next of a tag's panes got nothing, when these had it already. Who
/// sends it to the tag again would run it in them twice.
pub(super) fn after(had: &[wire::Match], mut why: Refusal) -> Refusal {
    let is_safe = had.is_empty() && !is_unknown(&why);
    if !had.is_empty() {
        let panes: Vec<_> = had
            .iter()
            .map(|one| from_here(one.alias.0).to_string())
            .collect();
        let panes = panes.join(", ");
        why.err.message = format!("{}; {panes} got it before that", why.err.message);
        let remedy = "do not send it to the tag again: send it to each pane that lacks it";
        remedy.clone_into(&mut why.err.remedy);
    }
    why.with_recovery(retry(is_safe))
}

/// What `--when-quiet` and `--timeout` ask for.
pub(super) fn quiet(quiet: Option<DurationArg>, timeout: Option<DurationArg>) -> Option<Quiet> {
    let patience = timeout.map_or(DEFAULT_QUIET_TIMEOUT, DurationArg::get);
    quiet.map(|quiet| (quiet.get(), patience))
}

impl Server {
    /// Type `keys` into one, and say how many events that were.
    async fn keys_in(
        &mut self,
        to: &wire::Match,
        keys: &[String],
        quiet: Option<Quiet>,
    ) -> Result<usize, Refusal> {
        let typed = self.keys_for(to, keys).await?;
        self.type_in(to, &typed, quiet, None).await?;
        Ok(typed.len())
    }

    /// The events that `keys` are to the program in `to`.
    ///
    /// They are what a person would type, so that `:q` and Enter end an editor.
    /// An agent takes text and an Enter that come at once for one paste, and
    /// submits nothing. So its text is a paste and the Enter a key, and that is
    /// how text of several lines goes to any program.
    async fn keys_for(
        &mut self,
        to: &wire::Match,
        keys: &[String],
    ) -> Result<Vec<InputEvent>, Refusal> {
        let submitted = events_for(keys);
        let typed: Vec<_> = keys
            .iter()
            .flat_map(|key| events_for(std::slice::from_ref(key)))
            .collect();
        if typed == submitted || keys.iter().any(|key| key.contains('\n')) {
            return Ok(submitted);
        }
        let key = watched(self, to).await?;
        let is_agent = read_all(self.view()?)
            .iter()
            .any(|one| one.key == key && one.is_agent);
        Ok(if is_agent { submitted } else { typed })
    }

    /// Put events into a block, with nothing of anyone else between them, and
    /// say what that is called.
    ///
    /// Only while `agent` reads there, if there is one: a shell would run what
    /// is typed for an agent that ended. The server looks, right before it
    /// types. For an older one this looks before every try.
    pub(super) async fn type_in(
        &mut self,
        to: &wire::Match,
        events: &[InputEvent],
        quiet: Option<Quiet>,
        agent: Option<String>,
    ) -> Result<wire::OperationId, Refusal> {
        let mut sending = Sending {
            operation: wire::OperationId::from_bytes(*uuid::Uuid::new_v4().as_bytes()),
            block: to.block,
            act: Act::Program,
            input: wire::Opaque::new(EVENTS, events_bytes(events)),
            quiet_ms: quiet.map(|(quiet, _)| u32::try_from(quiet.as_millis()).unwrap_or(u32::MAX)),
            for_reader: None,
        };
        let run = self.run_in(to);
        let until = quiet.map(|(_, patience)| Instant::now() + patience);
        let mut is_first = true;
        loop {
            sending.for_reader = agent.clone().filter(|_| self.link.looks_who_reads());
            if sending.for_reader.is_none() && agent.is_some() {
                self.still_reads(to, agent.as_deref())?;
            }
            let why = match self.link.send_input(&sending).await {
                Ok(()) => return Ok(sending.operation),
                Err(LinkError::Refused(why)) => why,
                // The server that takes its place knows this operation, so
                // nothing goes in twice.
                Err(why) if why.is_lost() && is_first => {
                    is_first = false;
                    let again = self.again();
                    let again = match until {
                        Some(until) => timeout_at(until, again).await,
                        None => Ok(again.await),
                    };
                    let Ok(again) = again else {
                        return Err(Refusal::new(
                            codes::OUTCOME_UNKNOWN,
                            "the server went away before it said whether this was sent",
                            "",
                            EXIT_FAILURE,
                        ));
                    };
                    again?;
                    if self.run_in(to) != run {
                        return Err(Refusal::new(
                            codes::OUTCOME_UNKNOWN,
                            "what ran there ended while the server was replaced, and nobody can \
                             say whether it got this",
                            "",
                            EXIT_FAILURE,
                        ));
                    }
                    continue;
                }
                Err(why) => return Err(why.into()),
            };
            let reason = why.refusal.as_ref().map(|refusal| refusal.reason.as_str());
            let (Some("not_taken"), Some(until)) = (reason, until) else {
                return Err(LinkError::Refused(why).into());
            };
            if Instant::now() >= until {
                let message = "someone kept typing there, so nothing was sent";
                return Err(Refusal::new(
                    codes::TIMED_OUT,
                    message,
                    "",
                    EXIT_WAIT_TIMEOUT,
                ));
            }
            self.listen(LOOK).await?;
            // Nothing went in, and that is remembered for the old one.
            sending.operation = wire::OperationId::from_bytes(*uuid::Uuid::new_v4().as_bytes());
        }
    }

    /// Take in for this long what the server says.
    async fn listen(&mut self, long: Duration) -> Result<(), Refusal> {
        let end = Instant::now() + long;
        while let Ok(said) = tokio::time::timeout_at(end, self.link.next()).await {
            match said {
                Ok(_) => {}
                // Whoever sends next finds out, and comes back.
                Err(why) if why.is_lost() => return Ok(()),
                Err(why) => return Err(why.into()),
            }
        }
        Ok(())
    }

    fn still_reads(&self, to: &wire::Match, agent: Option<&str>) -> Result<(), Refusal> {
        let key = same(&to.block.block).map_err(LinkError::from)?;
        let now = self.agent(key, None)?;
        if now.is_some_and(|now| now.kind.as_deref() == agent) {
            return Ok(());
        }
        let why = "the agent it is for does not read there any more, so nothing was sent";
        Err(Refusal::new(codes::AGENT_MISMATCH, why, "", EXIT_USAGE))
    }

    /// What runs in a block whose session is watched.
    pub(super) fn run_in(&self, found: &wire::Match) -> Option<RunId> {
        let key = same(&found.block.block).ok()?;
        let block = self.link.mirror().view()?.block(key)?;
        Some(block.run.as_ref()?.id)
    }

    /// Whether it was started again since `run`, as after a restart of its
    /// server. Then that one has ended, and nothing more is known of it.
    pub(super) fn is_after(&self, found: &wire::Match, run: Option<RunId>) -> bool {
        let now = self.run_in(found);
        run.is_some() && now.is_some() && now != run
    }
}
