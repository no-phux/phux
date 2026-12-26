use std::io::Read;
use std::path::PathBuf;
use std::process::ExitCode;

use phux_client::read::Verb;
use phux_client::send_keys::{PastedDocument, QuietSend, SendFailure, SentDocument};
use phux_protocol::input::paste::PasteTrust;

use crate::commands::ctx;
use crate::commands::json_err::{Refusal, codes};
use crate::commands::send_keys::{input_failure, not_quiet, report_receipt};
use crate::commands::{parse_target, resolve_targets_for_input};

/// `phux paste TARGET [TEXT]` — paste `TEXT` (or all of stdin) into one pane
/// as a single `InputEvent::Paste` over `ROUTE_INPUT`, without attaching; the
/// server picks bracketed or raw delivery from DEC mode 2004. Trusted by
/// default like `send-keys`; `--untrusted` opts into the server's paste gate.
/// `--when-quiet` sends it as one quiet-gated `APPLY_INPUT` instead, and
/// `--submit` (`phux send --submit`) adds Enter to that one `APPLY_INPUT`.
pub(crate) fn run(args: crate::commands::PasteArgs, socket: Option<PathBuf>) -> ExitCode {
    let json = args.json.json;
    let quiet = args.when_quiet.map(|quiet| {
        let timeout = args.timeout.map_or(
            phux_client::send_keys::DEFAULT_QUIET_TIMEOUT,
            crate::commands::duration::DurationArg::get,
        );
        (quiet.get(), timeout)
    });
    ctx::run_local(socket, json, |ctx| {
        let target = args.target.as_str();
        let selector = parse_target(Some(target))?;
        let data = payload(args.text)?;
        let trust = if args.untrusted {
            PasteTrust::Untrusted
        } else {
            PasteTrust::Trusted
        };
        ctx.rt.block_on(async {
            // A `#tag` reaches every pane that has it.
            let panes = resolve_targets_for_input(ctx.socket(), &selector, Verb::Paste).await?;
            let mut events = 0;
            let mut delivered = 0;
            for pane in &panes {
                // One input: it either reached the pane or was refused whole.
                let socket = ctx.socket();
                let sent = match quiet {
                    _ if args.submit => {
                        phux_client::send_keys::paste_submit(
                            socket,
                            pane,
                            data.clone(),
                            trust,
                            quiet,
                        )
                        .await
                    }
                    Some((quiet, timeout)) => {
                        phux_client::send_keys::paste_when_quiet(
                            socket,
                            pane,
                            data.clone(),
                            trust,
                            quiet,
                            timeout,
                        )
                        .await
                    }
                    None => {
                        phux_client::send_keys::paste_to(socket, pane.clone(), data.clone(), trust)
                            .await
                            .map(|()| QuietSend::Sent(1))
                            .map_err(|error| SendFailure {
                                delivered: 0,
                                error,
                            })
                    }
                };
                events = match sent.map_err(|failure| {
                    let delivered = delivered + failure.delivered;
                    input_failure(ctx, target, "paste", delivered, &failure.error)
                })? {
                    QuietSend::Sent(events) => events,
                    other => return Err(not_quiet(other, pane, delivered)),
                };
                delivered += events;
            }
            let receipt = PastedDocument {
                sent: SentDocument::new(&panes, events),
                untrusted: args.untrusted,
            };
            Ok(report_receipt(json, &receipt))
        })
    })
}

/// [`payload_from`] with this process's stdin.
pub(crate) fn payload(text: Option<String>) -> Result<Vec<u8>, Refusal> {
    payload_from(text, &mut std::io::stdin().lock()).map_err(|err| {
        Refusal::new(
            codes::IO,
            format!("cannot read paste payload from stdin: {err}"),
            "pass the text as an argument, or pipe it on stdin",
            crate::exit_codes::EXIT_FAILURE,
        )
    })
}

/// The paste payload: `TEXT`, else every raw byte of stdin (not necessarily
/// UTF-8, trailing newlines included).
fn payload_from(text: Option<String>, stdin: &mut impl Read) -> std::io::Result<Vec<u8>> {
    if let Some(text) = text {
        Ok(text.into_bytes())
    } else {
        let mut buf = Vec::new();
        stdin.read_to_end(&mut buf)?;
        Ok(buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_argument_wins_over_stdin() {
        let mut stdin: &[u8] = b"stdin must not be read";
        let payload = payload_from(Some("from the arg".to_owned()), &mut stdin).unwrap();
        assert_eq!(payload, b"from the arg");
        assert_eq!(
            stdin, b"stdin must not be read",
            "TEXT form must not consume stdin",
        );
    }

    #[test]
    fn omitted_text_reads_all_of_stdin() {
        let mut stdin: &[u8] = b"line one\nline two\n";
        let payload = payload_from(None, &mut stdin).unwrap();
        assert_eq!(payload, b"line one\nline two\n");
        assert!(stdin.is_empty(), "stdin must be drained");
    }
}
