// -----------------------------------------------------------------------------
// Watching a window or display needs its class grant (`docs/authority.md`).
// -----------------------------------------------------------------------------

fn attach_resource(target: &WireResourceId) -> Command {
    Command::attach_terminal(target.clone(), None)
}
