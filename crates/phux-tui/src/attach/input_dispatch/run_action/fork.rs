//! `fork-agent`: copy the focused agent's conversation into a new pane.

use std::path::Path;
use std::process::{Command, Stdio};

use phux_protocol::ResourceId;

use crate::attach::input_dispatch::args::str_arg;

use super::ActionCall;

/// Run `phux agent fork` on the focused pane and show what it said. It
/// owns the template, session-id and placement rules; `place = "tab"` opens
/// the fork in a new tab instead of a split.
pub(in crate::attach) fn fork_agent(
    ActionCall {
        resolved,
        ctx,
        focused,
        ..
    }: ActionCall<'_, '_>,
) {
    let tab = str_arg(resolved, "place").as_deref() == Some("tab");
    let said = match (ctx.control_dial, focused) {
        (Some(crate::attach::Dial::Uds(socket)), Some(ResourceId::Local { id })) => {
            let program = std::env::current_exe().unwrap_or_else(|_| "phux".into());
            fork(&program, socket, *id, tab)
        }
        (_, None) => "no pane is focused".to_owned(),
        // The agent's session and template are the server host's.
        _ => "this pane is on another machine; run `phux agent fork` there".to_owned(),
    };
    *ctx.rename_notice = Some(said);
}

/// What `phux agent fork` opened (piped, it prints the new pane's id), or
/// the first line of why not.
// ponytail: blocks the UI while the fork's pane is created; move it to a
// task if that becomes noticeable.
fn fork(program: &Path, socket: &Path, pane: u32, tab: bool) -> String {
    let mut command = Command::new(program);
    command
        .arg("--socket")
        .arg(socket)
        .args(["agent", "fork", &format!("@{pane}")]);
    if tab {
        command.arg("--tab");
    }
    let out = match command.stdin(Stdio::null()).output() {
        Ok(out) => out,
        Err(err) => return format!("could not run phux agent fork: {err}"),
    };
    if out.status.success() {
        let child = String::from_utf8_lossy(&out.stdout);
        return format!("forked @{pane} into {}", child.trim());
    }
    let why = String::from_utf8_lossy(&out.stderr);
    let line = why.lines().find(|line| !line.trim().is_empty());
    line.unwrap_or("phux agent fork failed").trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn the_fork_names_the_pane_and_a_refusal_is_what_is_shown() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("phux");
        let script = |body: &str| {
            std::fs::write(&path, format!("#!/bin/sh\n{body}\n"))?;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
        };
        script(r#"[ "$3 $4 $5 $6" = "agent fork @3 --tab" ] && echo @9"#)?;
        assert_eq!(
            fork(&path, Path::new("/tmp/s.sock"), 3, true),
            "forked @3 into @9"
        );
        script("printf 'phux: error: pane @3 has no agent session\\n  hint\\n' >&2; exit 2")?;
        assert_eq!(
            fork(&path, Path::new("/tmp/s.sock"), 3, false),
            "phux: error: pane @3 has no agent session"
        );
        Ok(())
    }
}
