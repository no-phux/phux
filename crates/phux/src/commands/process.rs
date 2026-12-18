//! JSON CLI for local process control.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use phux_client::attach::connection::Connection;
use phux_config::socket::default_socket_path;
use phux_protocol::api::ExecutionRef;
use phux_protocol::ids::{OperationId, parse_hex16};

use super::json_err::{Refusal, codes};
use super::{ProcessAction, ProcessArgs, block_on};
use crate::exit_codes::{EXIT_FAILURE, EXIT_USAGE};

fn parse_stop(operation: &str, json: &str) -> Result<ExecutionRef, String> {
    parse_hex16(operation)
        .and_then(OperationId::new)
        .ok_or("invalid stop operation ID")?;
    let execution: ExecutionRef =
        serde_json::from_str(json).map_err(|e| format!("invalid --execution-json: {e}"))?;
    execution.validated()?;
    Ok(execution)
}

pub(crate) fn run(args: &ProcessArgs, socket: Option<PathBuf>) -> ExitCode {
    if let ProcessAction::Create { cwd, argv, .. } = &args.action
        && (!Path::new(cwd).is_absolute()
            || argv.first().is_none_or(|p| !Path::new(p).is_absolute()))
    {
        return Refusal::new(
            codes::INVALID_LAUNCH_ARGV,
            "process create requires absolute paths for --cwd and the program",
            "Use --cwd /absolute/directory -- /absolute/program [args...]",
            EXIT_USAGE,
        )
        .emit(true);
    }
    let socket = socket.unwrap_or_else(default_socket_path);
    block_on(async {
        dispatch(&args.action, &socket)
            .await
            .unwrap_or_else(|error| error.emit(true))
    })
}

async fn dispatch(action: &ProcessAction, socket: &Path) -> Result<ExitCode, Refusal> {
    let connect = async {
        Connection::connect(socket)
            .await
            .map_err(|err| Refusal::no_server(&err, socket, "process"))
    };
    let result = match action {
        ProcessAction::Stop {
            yes,
            operation,
            execution_json,
        } => {
            let execution = parse_stop(operation, execution_json).map_err(|error| {
                Refusal::new(
                    codes::CLI_ERROR,
                    error,
                    "Use a new 32-hex --operation and pass execution_ref as --execution-json.",
                    EXIT_USAGE,
                )
            })?;
            let action = format!(
                "force-stop process {} activation {} (SIGKILL)",
                execution.resource, execution.activation
            );
            if let Err(code) = super::confirm::confirmed_for(true, *yes, &action) {
                return Ok(code);
            }
            let accepted = phux_client::process::stop(&mut connect.await?, operation, &execution)
                .await
                .map_err(|error| {
                    Refusal::new(
                        codes::CLI_ERROR,
                        error,
                        "Retry an uncertain stop with the same --operation and --execution-json.",
                        EXIT_FAILURE,
                    )
                })?;
            return Ok(crate::output::json(&serde_json::json!({
                "accepted": true,
                "idempotency_key": accepted.to_hex(),
                "execution_ref": execution,
            })));
        }
        ProcessAction::Create {
            session,
            operation,
            cwd,
            argv,
        } => phux_client::process::create(&mut connect.await?, session, operation, argv, cwd).await,
        ProcessAction::Operation { session, operation } => {
            phux_client::process::operation(&mut connect.await?, session, operation).await
        }
    };
    let receipt = result.map_err(|error| {
        Refusal::new(
            codes::CLI_ERROR,
            error,
            "Use `phux process operation` with the original --session and --operation to check an uncertain outcome.",
            EXIT_FAILURE,
        )
    })?;
    Ok(crate::output::json(&receipt))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_requires_a_valid_operation_and_exact_execution() {
        let operation = "0123456789abcdef0123456789abcdef";
        let json = r#"{"authority":"aebagbafaydqqcikbmga2dqpca","resource":"aebagbafaydqqcikbmga2dqpca","activation":7,"instance":"abcdef1234567890abcdef1234567890"}"#;
        assert_eq!(parse_stop(operation, json).map(|pin| pin.activation), Ok(7));
        assert!(parse_stop(&"0".repeat(32), json).is_err());
        assert!(parse_stop(operation, "{}").is_err());
        assert!(parse_stop(operation, &json.replace(":7,", ":0,")).is_err());
    }
}
