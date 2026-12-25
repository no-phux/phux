//! `Command::Checkout`: finds the Terminal it names and asks [`crate::about`].

use phux_protocol::checkout::CheckoutRequest;
use phux_protocol::ids::ResourceId as WireResourceId;
use phux_protocol::wire::frame::{CommandResult, CommandValue};
use phux_terminal_api::actor::TerminalResource as _;

use crate::about;
use crate::state::SharedState;

/// Answer one checkout request for a local Terminal.
pub(in crate::runtime) async fn handle(
    state: &SharedState,
    terminal_id: &WireResourceId,
    request: CheckoutRequest,
    contract: u8,
) -> CommandResult {
    let handle = state.with(|s| {
        s.idspace
            .resource_from_wire(terminal_id)
            .and_then(|core| s.resources().handle(core).cloned())
    });
    let Some(handle) = handle else {
        return crate::runtime::commands::terminal_not_found(terminal_id);
    };
    let terminal = match handle.terminal() {
        Ok(terminal) => terminal,
        Err(error) => return crate::runtime::commands::wrong_resource_kind(error),
    };
    let answer = about::checkout::of_terminal(terminal, request).await;
    CommandResult::OkWith(CommandValue::Checkout(Box::new(
        answer.for_contract(contract),
    )))
}
