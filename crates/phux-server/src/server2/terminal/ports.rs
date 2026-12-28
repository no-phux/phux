//! Which TCP ports the programs in a terminal listen on: the method [`PORTS`].
//! The system is asked when somebody asks, and never in between.

use phux_core::activation::ProcIdentity;
use phux_core::block::Opaque;
use phux_protocol::kinds::Verb;
use phux_protocol::v2::terminal::{PORTS, PORTS_JSON};
use phux_resource::creator::{CallFailed, Effect, Local, MethodSpec, Need, Refused, Repeat};
use phux_resource::proc_query::listening_ports;

use super::{named, ready};

pub(super) fn method() -> MethodSpec {
    MethodSpec {
        name: named(PORTS),
        effect: Effect::Read,
        need: Need::of(&[Verb::Observe]),
        drives: false,
        names: None,
        on_session: false,
        args_schema: None,
        result_schema: None,
        repeat: Repeat::Safe,
        timeout_ms: 10_000,
    }
}

/// Look at the program and all that it started.
pub(super) fn answer(program: Option<ProcIdentity>) -> Local<Result<Opaque, CallFailed>> {
    let Some(program) = program else {
        return ready(Err(unknown()));
    };
    Box::pin(async move {
        let look = tokio::task::spawn_blocking(move || listening_ports(program.pid));
        let ports = look.await.ok().flatten().ok_or_else(unknown)?;
        let json = serde_json::to_vec(&ports).map_err(|why| Refused::new(why.to_string()))?;
        Ok(Opaque {
            format: PORTS_JSON.into(),
            bytes: json.into(),
        })
    })
}

fn unknown() -> CallFailed {
    Refused::new("the system does not say what its programs listen on").into()
}
