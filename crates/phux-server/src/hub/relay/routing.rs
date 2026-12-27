//! Retagging satellite ids and routing commands to the satellite they address.

/// The one Terminal a command that relays verbatim addresses; `None` for
/// hub-local, batch-partitioned, or specially relayed commands.
macro_rules! single_target {
    ($command:expr) => {
        match $command {
            Command::DetachResource { terminal_id }
            | Command::GetScreen { terminal_id, .. }
            | Command::RouteInput { terminal_id, .. }
            | Command::GetTerminalState { terminal_id, .. }
            | Command::SubscribeResourceEvents { terminal_id, .. }
            | Command::AcquireInput { terminal_id, .. }
            | Command::ReleaseInput { terminal_id }
            | Command::SignalTerminal { terminal_id, .. }
            | Command::PutFile { terminal_id, .. }
            | Command::Checkout { terminal_id, .. }
            | Command::ReportAsked { terminal_id, .. }
            | Command::ReportAgentState { terminal_id, .. }
            | Command::KillResource { terminal_id, .. }
            | Command::KillResourceIf { terminal_id, .. }
            | Command::ApplyInput { terminal_id, .. }
            | Command::SendDocumentInput { terminal_id, .. } => Some(terminal_id),
            _ => None,
        }
    };
}
