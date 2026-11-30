use phux_protocol::forward::{ForwardDirection, ForwardListener, ForwardSpec};
use phux_protocol::wire::frame::{CommandResult, CommandValue, ErrorCode};
use tokio::sync::oneshot;

use super::Announced;
use crate::control::forward::announce_call;

fn listener(id: u64) -> ForwardListener {
    ForwardListener {
        id,
        direction: ForwardDirection::Local,
        client_id: 1,
        client_name: "rune".to_owned(),
        spec: ForwardSpec {
            listen_host: "127.0.0.1".to_owned(),
            listen_port: 5173,
            host: "localhost".to_owned(),
            port: 5173,
        },
        since_ms: 1,
        traffic: None,
    }
}

/// The answer is read where it is needed, the moment it is there: a stop
/// seen right after the reply finds the listener id without waiting on any
/// task.
#[test]
fn an_answer_that_arrived_is_taken_at_once() {
    let (reply, answer) = oneshot::channel();
    let mut announced = Announced::Pending {
        epoch: 3,
        call: announce_call(answer),
    };
    announced.settle();
    assert!(matches!(announced, Announced::Pending { epoch: 3, .. }));
    assert!(announced.current(3) && !announced.current(4));

    let value = CommandValue::ForwardListener(Box::new(listener(9)));
    reply.send(CommandResult::OkWith(value)).unwrap();
    announced.settle();
    assert!(matches!(announced, Announced::Yes { epoch: 3, id: 9 }));
}

/// A refusal, or a connection that ended first, leaves it unregistered, to
/// be announced again on the next connection.
#[test]
fn a_refused_or_lost_answer_leaves_it_unregistered() {
    let (reply, answer) = oneshot::channel();
    let mut refused = Announced::Pending {
        epoch: 1,
        call: announce_call(answer),
    };
    reply
        .send(CommandResult::error(ErrorCode::ResourceExhausted, "full"))
        .unwrap();
    refused.settle();
    assert!(matches!(refused, Announced::No));

    let (reply, answer) = oneshot::channel::<CommandResult>();
    let mut lost = Announced::Pending {
        epoch: 1,
        call: announce_call(answer),
    };
    drop(reply);
    lost.settle();
    assert!(matches!(lost, Announced::No));
    assert!(!lost.current(1));
}
