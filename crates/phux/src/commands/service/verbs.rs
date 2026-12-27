//! `phux service`: the verbs of the installed supervisor.

use std::path::PathBuf;
use std::process::ExitCode;

use super::{
    Takeover, run_install, run_logs, run_prune_logs, run_reconcile, run_status, run_uninstall,
    status_json,
};
use crate::commands::{ServiceAction, ServiceArgs};

pub(crate) fn run(args: ServiceArgs, socket: Option<PathBuf>) -> ExitCode {
    match args.action {
        ServiceAction::Install {
            quic,
            listen,
            restore,
            hub,
            adopt,
            print,
            json,
        } => crate::output::prose_as_json(json.json, "service install", || {
            run_install(
                quic,
                listen,
                restore,
                socket,
                hub,
                if adopt {
                    Takeover::Adopt
                } else {
                    Takeover::Refuse
                },
                print,
            )
        }),
        ServiceAction::Start { json } => {
            crate::output::prose_as_json(json.json, "service start", || {
                crate::commands::server::run_start(socket)
            })
        }
        ServiceAction::Reconcile { print, json } => {
            crate::output::prose_as_json(json.json, "service reconcile", || run_reconcile(print))
        }
        ServiceAction::Uninstall { json } => {
            crate::output::prose_as_json(json.json, "service uninstall", run_uninstall)
        }
        ServiceAction::Status { json } if json.json => status_json::run(),
        ServiceAction::Status { .. } => run_status(),
        ServiceAction::Logs { follow, lines } => run_logs(follow, lines),
        ServiceAction::PruneLogs { dry_run, json } => {
            crate::output::prose_as_json(json.json, "service prune-logs", || {
                run_prune_logs(dry_run)
            })
        }
    }
}
