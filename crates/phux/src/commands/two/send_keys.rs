//! `phux send-keys` on a 2.0 server.

use std::time::Duration;

use phux_client::blocks::{LinkError, Sending};
use phux_client::send_keys::{DEFAULT_QUIET_TIMEOUT, SentDocument, events_for};
use phux_protocol::ResourceId;
use phux_protocol::input::InputEvent;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::Act;
use phux_protocol::v2::terminal::{EVENTS, events_bytes};
use phux_protocol::v2::words::Target;
use tokio::time::Instant;

use super::{Done, Refusal, Two, codes};
use crate::commands::SendKeysArgs;
use crate::commands::duration::DurationArg;
use crate::commands::send_keys::{check_send_keys, key_spec_refusal, report_receipt};
use crate::exit_codes::EXIT_WAIT_TIMEOUT;

/// How often it is looked whether nobody types any more.
const LOOK: Duration = Duration::from_millis(200);

/// Only while nobody has typed for the first, and for how long that is waited
/// for.
pub(super) type Quiet = (Duration, Duration);

pub(super) async fn run(mut two: Two, args: SendKeysArgs) -> Done {
    check_send_keys(&args.keys).map_err(|why| key_spec_refusal(&why))?;
    let events = events_for(&args.keys);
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
    for one in &found {
        two.type_in(one, &events, quiet).await?;
    }
    let panes: Vec<_> = found
        .iter()
        .map(|one| ResourceId::local(one.alias.0))
        .collect();
    Ok(report_receipt(
        two.json,
        &SentDocument::new(&panes, events.len()),
    ))
}

/// What `--when-quiet` and `--timeout` ask for.
pub(super) fn quiet(quiet: Option<DurationArg>, timeout: Option<DurationArg>) -> Option<Quiet> {
    let patience = timeout.map_or(DEFAULT_QUIET_TIMEOUT, DurationArg::get);
    quiet.map(|quiet| (quiet.get(), patience))
}

impl Two {
    /// Put events into a block, with nothing of anyone else between them, and
    /// say what that is called.
    pub(super) async fn type_in(
        &mut self,
        to: &wire::Match,
        events: &[InputEvent],
        quiet: Option<Quiet>,
    ) -> Result<wire::OperationId, Refusal> {
        let mut sending = Sending {
            operation: wire::OperationId::from_bytes(*uuid::Uuid::new_v4().as_bytes()),
            block: to.block,
            act: Act::Program,
            input: wire::Opaque::new(EVENTS, events_bytes(events)),
            quiet_ms: quiet.map(|(quiet, _)| u32::try_from(quiet.as_millis()).unwrap_or(u32::MAX)),
        };
        let until = quiet.map(|(_, patience)| Instant::now() + patience);
        let mut is_first = true;
        loop {
            let why = match self.link.send_input(&sending).await {
                Ok(()) => return Ok(sending.operation),
                Err(LinkError::Refused(why)) => why,
                // The server that takes its place knows this operation, so
                // nothing goes in twice.
                Err(why) if why.is_lost() && is_first => {
                    is_first = false;
                    self.again().await?;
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
            tokio::time::sleep(LOOK).await;
            // Nothing went in, and that is remembered for the old one.
            sending.operation = wire::OperationId::from_bytes(*uuid::Uuid::new_v4().as_bytes());
        }
    }
}
