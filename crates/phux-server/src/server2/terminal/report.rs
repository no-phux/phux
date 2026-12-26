//! What an integration's hook says that the agent in a terminal does. It is
//! one more thing that the detector goes by, beside the program's own word and
//! the screen, and the block's status says what comes of it.

use phux_agent_session::parent::{AgentParent, AgentParentRequest};
use phux_core::block::Opaque;
use phux_protocol::kinds::Verb;
use phux_protocol::v2::terminal::{REPORT, REPORT_ARGS, Report};
use phux_protocol::v2::{Activity, Open};
use phux_protocol::wire::frame::ReportedAgentState;
use phux_resource::creator::{Call, CallFailed, Effect, MethodSpec, Need, Refused, Repeat};
use tokio::sync::oneshot;

use super::asks::{read, sent};
use super::named;

/// It, as it is declared. To say the same again changes nothing.
pub(super) fn method() -> MethodSpec {
    MethodSpec {
        name: named(REPORT),
        effect: Effect::Write,
        need: Need::of(&[Verb::Bind]),
        drives: false,
        args_schema: None,
        result_schema: None,
        repeat: Repeat::Safe,
        timeout_ms: 10_000,
    }
}

/// `parent` hears what is said of the agent in a terminal. One that needs
/// nobody has `went_on`.
pub(super) async fn answer(
    parent: Option<AgentParent>,
    went_on: impl FnOnce(),
    call: Call,
) -> Result<Opaque, CallFailed> {
    let report: Report = read(&call, REPORT_ARGS)?;
    let state = match report.activity {
        Open::Known(Activity::Working) => ReportedAgentState::Working,
        Open::Known(Activity::NeedsYou) => ReportedAgentState::Blocked,
        Open::Known(Activity::Done) => ReportedAgentState::Done,
        _ => return Err(Refused::new("a hook says working, needs_you or done").into()),
    };
    if state != ReportedAgentState::Blocked {
        went_on();
    }
    let gone = || Refused::new("its program is gone");
    let parent = parent.ok_or_else(|| Refused::new("nothing looks for an agent there"))?;
    let (reply, heard) = oneshot::channel();
    let request = AgentParentRequest::ReportState { state, reply };
    parent.mailbox.send(request).await.map_err(|_| gone())?;
    let heard = heard.await.map_err(|_| gone())?;
    heard
        .map(|()| sent())
        .map_err(|why| Refused::new(why).into())
}
