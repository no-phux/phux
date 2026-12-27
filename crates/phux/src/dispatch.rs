//! Where each subcommand goes: to the server, or to what this program does itself.

use std::process::ExitCode;

use crate::commands::{self, Command};
use crate::skill;

/// Run `command` on the computer its target is on.
pub(crate) fn dispatch(
    mut command: Option<Command>,
    socket: Option<std::path::PathBuf>,
    root_rec: &commands::RecOpts,
    root_remote: Option<String>,
) -> ExitCode {
    let far = match command
        .as_mut()
        .map(|command| commands::attach::far::open(command, socket.as_deref()))
        .transpose()
    {
        Ok(far) => far.flatten(),
        Err(code) => return code,
    };
    let socket = far.as_ref().map(|far| far.socket().to_owned()).or(socket);
    let Some(command) = command else {
        return root_remote.map_or_else(
            || commands::two::alone(socket.as_deref(), root_rec),
            |computer| commands::attach_cli::there(&computer, root_rec),
        );
    };
    // The server at the end of the way is asked, whichever computer has it.
    match commands::two::run(command, socket.as_deref()) {
        Ok(code) => code,
        Err(command) => run(*command, socket),
    }
}

/// What asks no server, or finds out by itself which there is.
#[allow(
    clippy::too_many_lines,
    reason = "one match arm per subcommand; a flat table is clearer whole than split."
)]
fn run(command: Command, socket: Option<std::path::PathBuf>) -> ExitCode {
    match command {
        Command::AgentStatsWorker { publish } => commands::agent_stats::run(publish, socket),
        Command::Attach(args) => commands::attach_cli::run(args, socket),
        Command::Server(args) => commands::server::run(args, socket),
        Command::RuntimeInfo(args) => commands::runtime_info::run(args.json.json),
        Command::Update(args) => commands::update::run(args, socket.as_deref()),
        Command::Channel(args) => commands::channel::run(args, socket.as_deref()),
        Command::Upgrade(args) => commands::upgrade::run_upgrade(socket, args.all, args.json.json),
        Command::Kill(args) if args.server => {
            commands::kill::kill_server(args.remote.remote.is_some(), socket)
        }
        Command::Launch(args) => commands::launch::run(args),
        Command::Rec(args) => commands::rec::run(args),
        Command::Play(args) => commands::play::run(args, socket),
        Command::Pick(args) => commands::pick::run(args),
        Command::Agent(args) => commands::agent::run(args, socket),
        Command::Config(args) => commands::config::run_config(&args.action, socket),
        Command::Migrate(args) => commands::migrate::run(args, socket),
        Command::Plugin(args) => commands::plugin::run(&args.action, socket),
        Command::Lua(args) => commands::lua::run(args, socket),
        Command::Theme(args) => commands::theme::run(args, socket),
        Command::Omarchy(args) => commands::omarchy::run_omarchy(&args.action, socket),
        Command::Terminfo(args) => commands::terminfo::run(&args.action),
        Command::Archive(args) => commands::archive::run_archive(&args.action),
        Command::AgentPipe(args) => commands::agent_pipe::run(&args.host),
        Command::HostPipe(args) => {
            use phux_client::attach::NoServer;
            let no_server = if args.start {
                NoServer::Start
            } else {
                NoServer::Say
            };
            commands::attach::host_pipe::run(&args.host, args.socket.as_deref(), no_server)
        }
        Command::TargetPipe(args) => {
            use commands::attach::far::{Asks, pipe};
            let asks = if args.reads { Asks::Read } else { Asks::Change };
            pipe(args.targets, asks)
        }
        Command::StdioBridge(_) => commands::stdio_bridge::run_stdio_bridge(socket),
        Command::Bootstrap(args) => commands::bootstrap::run(args, socket),
        Command::Relay(args) => commands::relay::run(args, socket),
        Command::Pair(args) => commands::pair::run(args, socket),
        Command::Policy(args) => commands::policy::run(&args),
        Command::Workload(args) => commands::workload::run(args),
        Command::Fleet(args) => commands::fleet::run(&args, socket),
        Command::Completion(args) => commands::completion::run(args),
        Command::Man(_) => commands::man::run(),
        // Returned above, before process-global setup.
        Command::Mcp(..) => ExitCode::FAILURE,
        Command::Skill(args) => skill::dispatch(args.action, args.scope, socket),
        Command::Mission(args) => commands::mission::run(args, socket),
        Command::Mail(args) => commands::coord::mail(args),
        #[cfg(feature = "decision-inbox")]
        Command::Decision(args) => commands::decision::run(&args, socket.as_deref()),
        Command::Share(args) => commands::share::run(args, socket),
        Command::Chat(args) => commands::chat::run(args, socket),
        Command::Claim(args) => commands::coord::claim(args),
        Command::Worktree(args) => commands::worktree::run(args, socket),
        Command::Project(args) => commands::project::run_project(&args.action, socket),
        Command::Doctor(args) => commands::doctor::run(args, socket),
        Command::Logs(args) => commands::logs::run(args),
        Command::PreviewUpgrade(args) => commands::preview_upgrade::run(args, socket),
        Command::Creator(args) => commands::creator::run(args, socket),
        Command::Audit(args) => commands::audit::run(args, socket),
        Command::Report(args) => commands::report::run(args),
        Command::Host(args) => commands::host::run(args),
        Command::Service(args) => commands::service::run(args, socket),
        Command::GenReferenceDocs(args) => commands::gen_reference_docs::run(args),
        // The server has the others.
        other => commands::two::refused(&other),
    }
}
