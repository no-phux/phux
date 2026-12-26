//! `phux send-keys` on a 2.0 server.

use std::time::Duration;

use phux_client::blocks::{LinkError, Sending, same};
use phux_client::send_keys::{DEFAULT_QUIET_TIMEOUT, SentDocument, events_for};
use phux_core::block::RunId;
use phux_protocol::ResourceId;
use phux_protocol::input::InputEvent;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::Act;
use phux_protocol::v2::terminal::{EVENTS, events_bytes};
use phux_protocol::v2::words::Target;
use tokio::time::Instant;

use super::agents::{read_all, watched};
use super::{Done, Refusal, Two, codes};
use crate::commands::SendKeysArgs;
use crate::commands::duration::DurationArg;
use crate::commands::send_keys::{check_send_keys, key_spec_refusal, report_receipt};
use crate::exit_codes::{EXIT_FAILURE, EXIT_USAGE, EXIT_WAIT_TIMEOUT};

/// How often it is looked whether nobody types any more.
const LOOK: Duration = Duration::from_millis(200);

/// Only while nobody has typed for the first, and for how long that is waited
/// for.
pub(super) type Quiet = (Duration, Duration);

pub(super) async fn run(mut two: Two, args: SendKeysArgs) -> Done {
    check_send_keys(&args.keys).map_err(|why| key_spec_refusal(&why))?;
    let quiet = quiet(args.when_quiet, args.timeout);
    // A `#tag` reaches every block that has it, as it does on 1.x.
    let found = if matches!(
        super::aim::read(&args.target).map(|said| said.target),
        Ok(Target::Tag(_))
    ) {
        two.tagged(&args.target).await?
    } else {
        vec![two.block(&args.target).await?]
    };
    let mut events = 0;
    for one in &found {
        let typed = two.keys_for(one, &args.keys).await?;
        two.type_in(one, &typed, quiet, None).await?;
        events = events.max(typed.len());
    }
    let panes: Vec<_> = found
        .iter()
        .map(|one| ResourceId::local(one.alias.0))
        .collect();
    Ok(report_receipt(two.json, &SentDocument::new(&panes, events)))
}

/// What `--when-quiet` and `--timeout` ask for.
pub(super) fn quiet(quiet: Option<DurationArg>, timeout: Option<DurationArg>) -> Option<Quiet> {
    let patience = timeout.map_or(DEFAULT_QUIET_TIMEOUT, DurationArg::get);
    quiet.map(|quiet| (quiet.get(), patience))
}

impl Two {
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
                    self.again().await?;
                    if self.run_in(to) != run {
                        return Err(Refusal::new(
                            codes::NO_SUCH_TARGET,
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
    fn run_in(&self, found: &wire::Match) -> Option<RunId> {
        let key = same(&found.block.block).ok()?;
        let block = self.link.mirror().view()?.block(key)?;
        Some(block.run.as_ref()?.id)
    }
}
