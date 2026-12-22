//! `phux open-url`: ask the person typing in this pane to open a link on
//! their own machine (`docs/ssh.md#opening-links`).

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use phux_client::attach::connection::Connection;
use phux_protocol::caps::ServerFeatureExt;
use phux_protocol::ids::ResourceId;
use phux_protocol::open_url::{OPEN_URL_SECS, OpenUrlOp};
use phux_protocol::wire::frame::{Command, CommandResult, ErrorCode};

use crate::commands::ctx;
use crate::commands::json_err::{Refusal, codes};
use crate::exit_codes::{EXIT_FAILURE, EXIT_USAGE};

/// The server answers within [`OPEN_URL_SECS`]; the rest is for the trip.
const REPLY_DEADLINE: Duration = Duration::from_secs(OPEN_URL_SECS + 10);

pub(crate) fn run(args: &crate::commands::OpenUrlArgs, socket: Option<PathBuf>) -> ExitCode {
    ctx::run_local(socket, args.json, |ctx| {
        let own = crate::environment::own_pane_on(ctx.socket());
        let pane = own.target().ok_or_else(|| {
            let remedy = "run it in a pane of the server it talks to";
            Refusal::new(
                codes::USAGE_ERROR,
                own.unconfirmed().map_or_else(
                    || "not running in a phux pane".to_owned(),
                    ToString::to_string,
                ),
                remedy,
                EXIT_USAGE,
            )
        })?;
        ctx.rt.block_on(async {
            let unreachable = |err| ctx.unreachable(&err, "open-url");
            let mut conn = Connection::connect(ctx.socket())
                .await
                .map_err(unreachable)?;
            if !conn
                .server_features_ext()
                .contains(ServerFeatureExt::OpenUrl)
            {
                return Err(refused(
                    codes::SERVER_TOO_OLD,
                    "this server can't open links on a client",
                ));
            }
            // A person answers this one.
            conn.set_reply_deadline(Some(REPLY_DEADLINE));
            let command = Command::OpenUrl {
                terminal_id: ResourceId::local(pane),
                op: OpenUrlOp::Request {
                    url: args.url.clone(),
                },
            };
            let reply = conn.request(1, command).await.map_err(unreachable)?;
            match reply.into_parts().0 {
                CommandResult::Error {
                    code: ErrorCode::ClientNotFound,
                    ..
                } => Err(no_opener(&args.url, &crate::commands::ls::local_hostname())),
                CommandResult::Error { message, .. } => {
                    Err(refused(codes::TRANSPORT, &format!("not opened: {message}")))
                }
                _ if args.json => Ok(crate::output::json(&serde_json::json!({
                    "schema_version": 1,
                    "url": args.url,
                    "opened": true,
                }))),
                _ => Ok(ExitCode::SUCCESS),
            }
        })
    })
}

fn refused(code: &'static str, message: &str) -> Refusal {
    Refusal::new(code, message, "", EXIT_FAILURE)
}

/// No attached client here opens links (none is attached, or the one typing
/// runs where there is no browser): hand the person the link, and for a link
/// back to a port on `host`, the forward that reaches it from their machine.
fn no_opener(url: &str, host: &str) -> Refusal {
    use phux_client::local_forward::LoopbackLink;
    let port = LoopbackLink::parse(url)
        .or_else(|| LoopbackLink::callback_in(url))
        .map(|link| link.port());
    let open = format!("open it yourself: {url}");
    let remedy = match port {
        Some(port) => format!(
            "{open}\nto reach port {port} on {host} from your machine, run \
             `phux forward -L {port} --remote {host}` there first"
        ),
        None => open,
    };
    Refusal::new(
        codes::TRANSPORT,
        format!("this terminal can't open links on {host}"),
        remedy,
        EXIT_FAILURE,
    )
}

#[cfg(test)]
mod tests {
    use super::no_opener;

    #[test]
    fn no_opener_hands_over_the_link_and_the_forward_for_a_local_port() {
        let local = no_opener("http://localhost:18765/callback", "fr-host");
        assert_eq!(
            local.err.message,
            "this terminal can't open links on fr-host"
        );
        assert!(
            local
                .err
                .remedy
                .starts_with("open it yourself: http://localhost:18765/callback\n"),
            "{}",
            local.err.remedy
        );
        assert!(
            local
                .err
                .remedy
                .contains("`phux forward -L 18765 --remote fr-host`"),
            "{}",
            local.err.remedy
        );
        let signin = no_opener(
            "https://auth.example/login?redirect_uri=http%3A%2F%2Flocalhost%3A9000%2Fcb",
            "fr-host",
        );
        assert!(
            signin.err.remedy.contains("-L 9000 "),
            "{}",
            signin.err.remedy
        );
        let web = no_opener("https://phux.sh", "fr-host");
        assert_eq!(web.err.remedy, "open it yourself: https://phux.sh");
    }
}
