use std::path::PathBuf;
use std::process::ExitCode;

use crate::commands::attach::far::address;
use phux_client::ask::AskedPayload;
use phux_client::attach::AttachError;
use phux_client::read::Verb;
use phux_protocol::ResourceId;

use crate::commands::json_err::{Refusal, codes};
use crate::commands::targets::own_or_focused;
use crate::commands::{ctx, parse_selector, resolve_terminal_target};
use crate::exit_codes::{EXIT_FAILURE, EXIT_USAGE};

pub(crate) fn run(args: crate::commands::AskArgs, socket: Option<PathBuf>) -> ExitCode {
    let (target, json) = (args.target.as_str(), args.json.json);
    let question = match args.asks() {
        Ok(_) if args.wait => return only_two("--wait").emit(json),
        Ok(Some(question)) => question.to_owned(),
        Ok(None) => return only_two("--result").emit(json),
        Err(why) => return why.emit(json),
    };
    let selector = match parse_selector(Some(target), json) {
        Ok(sel) => sel,
        Err(code) => return code,
    };
    let resource = match args.surface.as_deref().map(phux_client::ask::parse_surface) {
        None => None,
        Some(Ok(id)) => Some(id),
        Some(Err(message)) => {
            return Refusal::new(
                codes::INVALID_SELECTOR,
                message,
                "name the screen by its resource id: --surface @7",
                EXIT_FAILURE,
            )
            .emit(json);
        }
    };
    ctx::run_local(socket, json, |ctx| {
        ctx.rt.block_on(async {
            let selector = own_or_focused(selector, ctx.socket())?;
            let pane = resolve_terminal_target(ctx.socket(), &selector, Verb::Ask).await?;
            let payload = AskedPayload {
                id: ask_id(args.id),
                question,
                suggestions: args.suggestions,
                elapsed_seconds: args
                    .elapsed_seconds
                    .map(crate::commands::duration::DurationArg::secs),
                resource,
            };
            match phux_client::ask::report(ctx.socket(), pane.clone(), payload.clone()).await {
                Ok(()) => Ok(print_success(&pane, &payload, json)),
                Err(err @ AttachError::Io(_)) => Err(ctx.unreachable(&err, "ask")),
                Err(AttachError::Refused(msg) | AttachError::WrongResourceKind(msg)) => {
                    error!("cannot report ask for '{target}': {msg}");
                    Ok(ExitCode::FAILURE)
                }
                Err(err) => {
                    error!("ask failed: {err}");
                    Ok(ExitCode::FAILURE)
                }
            }
        })
    })
}

impl crate::commands::AskArgs {
    /// The question, or `None` for the answer to an earlier one.
    pub(crate) fn asks(&self) -> Result<Option<&str>, Refusal> {
        let why = match (&self.question, &self.result) {
            (Some(question), None) => return Ok(Some(question)),
            (None, Some(_)) => return Ok(None),
            (None, None) => "ask needs a question",
            (Some(_), Some(_)) => "--result asks nothing, so it takes no question",
        };
        Err(Refusal::new(codes::USAGE_ERROR, why, "", EXIT_USAGE))
    }
}

/// A 1.x server types the answer into the pane, and nobody else has it.
fn only_two(flag: &str) -> Refusal {
    Refusal::new(
        codes::UNSUPPORTED_SERVER,
        format!("{flag} needs a phux 2.0 server"),
        "",
        EXIT_USAGE,
    )
}

/// The id an answer is matched against. Without `--id` one is minted: an ask
/// with no id can be neither answered nor withdrawn.
fn ask_id(given: Option<String>) -> String {
    match given {
        Some(id) if !id.is_empty() => id,
        _ => format!("ask-{}", std::process::id()),
    }
}

fn print_success(pane: &ResourceId, payload: &AskedPayload, json: bool) -> ExitCode {
    if json {
        match serde_json::to_string_pretty(&payload.document(pane)) {
            Ok(line) => outln!("{line}"),
            Err(err) => {
                error!("failed to serialize ask: {err}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        outln!("{}", success_text(pane, payload));
    }
    ExitCode::SUCCESS
}

fn success_text(pane: &ResourceId, payload: &AskedPayload) -> String {
    format!("reported ask {} to {}", payload.id, address(pane))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn satellite_success_outputs_canonical_selector() {
        let pane = ResourceId::satellite("region/@build", 7);
        let payload = AskedPayload {
            id: "q1".to_owned(),
            question: "Continue?".to_owned(),
            suggestions: vec!["yes".to_owned()],
            elapsed_seconds: Some(5),
            resource: None,
        };
        let doc = serde_json::json!(payload.document(&pane));
        assert_eq!(doc["schema_version"], 1);
        assert_eq!(doc["terminal"], "region/@build/@7");
        assert_eq!(
            success_text(&pane, &payload),
            "reported ask q1 to region/@build/@7"
        );
    }
}
