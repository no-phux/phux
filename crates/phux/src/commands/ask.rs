use std::path::PathBuf;
use std::process::ExitCode;

use phux_client::ask::AskedPayload;
use phux_client::attach::AttachError;
use phux_client::read::Verb;
use phux_client::selector::{Selector, format_terminal_id};
use phux_protocol::ResourceId;

use crate::commands::{ctx, parse_selector, resolve_terminal_target};

pub(crate) fn run(args: crate::commands::AskArgs, socket: Option<PathBuf>) -> ExitCode {
    let (target, json) = (args.target.as_str(), args.json.json);
    let selector = match parse_selector(Some(target), json) {
        Ok(sel) => sel,
        Err(code) => return code,
    };
    let resource = match args.surface.as_deref().map(phux_client::ask::parse_surface) {
        None => None,
        Some(Ok(id)) => Some(id),
        Some(Err(message)) => {
            return crate::commands::json_err::Refusal::new(
                crate::commands::json_err::codes::INVALID_SELECTOR,
                message,
                "name the screen by its resource id: --surface @7",
                crate::exit_codes::EXIT_FAILURE,
            )
            .emit(json);
        }
    };
    ctx::run_local(socket, json, |ctx| {
        ctx.rt.block_on(async {
            // An agent asks from its own pane: there `.` is that pane, not
            // whichever pane a person last focused, maybe in another session.
            let own = if selector == Selector::Current {
                crate::environment::default_target_on(ctx.socket())?
            } else {
                None
            };
            let own = own.map(Selector::ResourceId);
            let selector = own.as_ref().unwrap_or(&selector);
            let pane = resolve_terminal_target(ctx.socket(), selector, Verb::Ask).await?;
            let payload = AskedPayload {
                id: ask_id(args.id),
                question: args.question,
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
    format!(
        "reported ask {} to {}",
        payload.id,
        format_terminal_id(pane)
    )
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
