use std::process::ExitCode;

use phux_client::session::RenameError;

use crate::commands::ctx;
use crate::commands::json_err::{CliError, Refusal, codes};
use crate::commands::partial::explained;
use crate::commands::server_target::{ServerSpec, ServerTarget};
use crate::exit_codes::{EXIT_FAILURE, EXIT_USAGE};

/// `phux rename TARGET NEW_NAME`. A pane selector labels that resource
/// ([`crate::commands::org::run_rename_resource`]). A session is renamed by
/// [`phux_client::session::rename_checked`]: one `SESSION_RENAME` against a
/// server that advertises `ORGANIZATION`, else the `SESSION_NAME_KEY` write,
/// checked against a fresh `GET_STATE` first (a no-op sends nothing) and
/// confirmed by a second. Exit 0 success, 1 no server or no such session,
/// 2 refusal.
pub(crate) fn run_rename(target: &str, new_name: &str, json: bool, server: ServerSpec) -> ExitCode {
    if crate::commands::org::names_resource(target) {
        return crate::commands::org::run_rename_resource(target, new_name, json, server);
    }
    ctx::run(server, "rename", json, |ctx| {
        ctx.rt
            .block_on(rename_session(&ctx.target, target, new_name, json))
    })
}

/// Version of the session `rename --json` document.
pub(crate) const RENAME_SCHEMA_VERSION: u8 = 1;

/// Rename the session `session` on `target`; see [`run_rename`].
pub(crate) async fn rename_session(
    target: &ServerTarget,
    session: &str,
    new_name: &str,
    json: bool,
) -> Result<ExitCode, Refusal> {
    let mut conn = target
        .connect()
        .await
        .map_err(|err| target.classify(&err, "rename"))?;

    // Session names are hub-local, so a partial fleet cannot hide the session
    // or a collision: warn and exit 0 (unlike `kill`/`tag`).
    let mut notices = Vec::new();
    let result =
        phux_client::session::rename_checked(&mut conn, session, new_name, &mut notices).await;
    for notice in &notices {
        warn!("{} saw only part of the fleet — {notice}", "rename");
    }
    result.map_err(|err| rename_refusal(target, session, err))?;
    conn.shutdown().await;
    if json {
        return Ok(crate::output::json(&phux_client::session::rename_document(
            session, new_name,
        )));
    }
    outln!(
        "renamed {} to {}",
        crate::output::quoted(session),
        crate::output::quoted(new_name)
    );
    Ok(ExitCode::SUCCESS)
}

/// A rename that did not happen: unreachable server, exit 1; no such
/// session, exit 1; or the server's refusal, exit 2.
fn rename_refusal(target: &ServerTarget, session: &str, err: RenameError) -> Refusal {
    if let RenameError::Attach(err) = err {
        return target.classify(&err, "rename");
    }
    if let RenameError::NoSuchSession(_) | RenameError::SessionGone = &err {
        let why = match err {
            RenameError::NoSuchSession(miss) => miss.why,
            _ => None,
        };
        let missing = CliError::new(
            codes::NO_SUCH_TARGET,
            format!("no such session: {session}"),
            "run `phux ls` to see session names",
        );
        return explained(missing, EXIT_FAILURE, why);
    }
    let session = crate::output::quoted(session);
    if matches!(err, RenameError::InvalidName(_)) {
        return Refusal::new(
            codes::INVALID_SESSION_NAME,
            format!("rename refused for session {session}: {}", err.reason()),
            crate::commands::targets::SESSION_NAME_REMEDY,
            EXIT_USAGE,
        );
    }
    Refusal::new(
        "server_error",
        format!("rename refused for session {session}: {}", err.reason()),
        "run `phux ls` to see session names; a NEW_NAME already in use is refused",
        EXIT_USAGE,
    )
}

/// Run `phux rename` as parsed.
pub(crate) fn run(
    args: crate::commands::RenameArgs,
    socket: Option<std::path::PathBuf>,
) -> ExitCode {
    let crate::commands::RenameArgs {
        target,
        new_name,
        json,
        remote,
    } = args;
    run_rename(&target, &new_name, json.json, remote.with_socket(socket))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rename_refusal_gives_naming_remedy_for_invalid_name() {
        let target = ServerTarget::local(std::path::Path::new("/tmp/phux-unused.sock"));
        let invalid = rename_refusal(
            &target,
            "work",
            RenameError::InvalidName(phux_client::rename::SessionNameError::Empty),
        );
        assert_eq!(invalid.err.code, codes::INVALID_SESSION_NAME);
        assert_eq!(invalid.exit, EXIT_USAGE);
        assert!(
            invalid.err.remedy.contains("pick a non-empty name"),
            "{}",
            invalid.err.remedy
        );

        let collision = rename_refusal(
            &target,
            "work",
            RenameError::AlreadyExists {
                new_name: "seed".to_owned(),
            },
        );
        assert_eq!(collision.err.code, "server_error");
        assert!(
            collision.err.remedy.contains("phux ls"),
            "{}",
            collision.err.remedy
        );
    }
}
