//! Isolated OSC 7577 cold-restart coverage, both off by default and explicitly
//! enabled for an allowlisted direct child of a real shell.

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::Output;
use std::time::Duration;

use crate::common;
use crate::hermetic;

const BUDGET: Duration = Duration::from_secs(30);

fn start(dir: &Path) -> hermetic::Server {
    hermetic::start_server(
        dir,
        &["--no-seed"],
        &[("HOME", dir.to_str().expect("UTF-8"))],
    )
}

fn phux(dir: &Path, args: &[&str]) -> Output {
    let socket = dir.join("s.sock");
    hermetic::await_success(dir, args, &[("PHUX_SOCKET", socket.as_path())])
}

fn screen_text(dir: &Path) -> String {
    let out = phux(dir, &["snapshot", "work", "--scrollback", "--json"]);
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
#[ignore = "restarts a real server; e2e lane"]
fn program_resume_off_ignores_a_signed_report_and_the_pane_comes_back() {
    let root = tempfile::tempdir().expect("tempdir");
    let dir = root.path().canonicalize().expect("canonical");
    hermetic::prepare_dirs(&dir);
    let marker = dir.join("ran");
    let env_file = dir.join("token-env");
    let shell = dir.join("pane.sh");
    std::fs::write(
        &shell,
        format!(
            r#"#!/bin/sh
marker={marker:?}
envfile={env:?}
if [ -e "$marker" ]; then
  echo CAME-BACK
  exec sleep 600
fi
touch "$marker"
if [ -n "${{OSC7577_TOKEN+x}}" ]; then
  printf 'set\n' > "$envfile"
else
  printf 'unset\n' > "$envfile"
fi
token=${{OSC7577_TOKEN:-dummy-token-replace-me}}
now=$(date +%s)
b64() {{ printf '%s' "$1" | base64 | tr -d '\n'; }}
body=$(printf 'pid=%s:time=%s:argv=%s,%s' "$$" "$now" "$(b64 echo)" "$(b64 RESUMED-7577)")
mac=$(printf '%s:%s' "$body" "$token" | {{ sha256sum 2>/dev/null || shasum -a 256; }} | cut -c1-64)
printf '\033]7577;%s:mac=%s\033\\' "$body" "$mac"
echo SENT-7577
exec sleep 600
"#,
            marker = marker.display(),
            env = env_file.display(),
        ),
    )
    .expect("pane script");
    std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    // Default `[restore]`: program-resume stays off. Only the shell is set,
    // so a relaunch is this script again and not a raw archived command.
    std::fs::write(
        dir.join("config/phux/config.toml"),
        format!("[defaults]\nshell = {:?}\n", shell.display()),
    )
    .expect("config");

    let mut server = start(&dir);
    let created = phux(&dir, &["new", "--json", "-s", "work"]);
    assert!(
        created.status.success(),
        "new failed: {}",
        String::from_utf8_lossy(&created.stderr)
    );
    common::until(BUDGET, || {
        screen_text(&dir).contains("SENT-7577").then_some(())
    })
    .expect("the signed report was written");
    assert_eq!(
        std::fs::read_to_string(&env_file)
            .expect("token env")
            .trim(),
        "unset"
    );
    server.sigkill();
    drop(server);

    let mut server = start(&dir);
    let dry = phux(&dir, &["restore", "--dry-run"]);
    let dry_text = String::from_utf8_lossy(&dry.stdout);
    assert!(
        !dry_text.contains("RESUMED-7577") && !dry_text.contains("resume"),
        "a signed report must not become a record: {dry_text}"
    );
    let restored = phux(&dir, &["restore", "--json"]);
    assert!(
        restored.status.success(),
        "restore failed: {} {}",
        String::from_utf8_lossy(&restored.stdout),
        String::from_utf8_lossy(&restored.stderr)
    );
    let screen = common::until(BUDGET, || {
        let text = screen_text(&dir);
        text.contains("CAME-BACK").then_some(text)
    })
    .expect("the shell came back");
    assert!(
        !screen.contains("RESUMED-7577"),
        "the signed command must not run: {screen}"
    );
    server.sigkill();
}

#[test]
#[ignore = "restarts a real PTY server twice; e2e lane, requires non-root"]
fn program_resume_allowlisted_child_runs_once_then_returns_to_shell() {
    assert_ne!(
        rustix::process::geteuid().as_raw(),
        0,
        "program resume intentionally refuses to execute commands as root"
    );
    let root = tempfile::tempdir().expect("tempdir");
    let dir = root.path().canonicalize().expect("canonical");
    hermetic::prepare_dirs(&dir);
    let cwd = dir.join("explicit-cwd");
    std::fs::create_dir(&cwd).expect("cwd");
    let helper = dir.join("resume-helper");
    let marker = dir.join("resume-runs");
    std::fs::write(
        &helper,
        format!(
            r#"#!/bin/sh
set -eu
if [ "${{1:-}}" = resumed ]; then
  pwd -P >> {marker:?}
  exit 0
fi
: "${{OSC7577_TOKEN:?missing pane token}}"
b64() {{ printf '%s' "$1" | base64 | tr -d '\n'; }}
now=$(date +%s)
body=$(printf 'pid=%s:time=%s:cwd=%s:argv=%s,%s' "$$" "$now" "$(b64 "$PWD")" "$(b64 "$0")" "$(b64 resumed)")
mac=$(printf '%s:%s' "$body" "$OSC7577_TOKEN" | {{ sha256sum 2>/dev/null || shasum -a 256; }} | cut -c1-64)
printf '\033]7577;%s:mac=%s\033\\' "$body" "$mac"
# Stay a live foreground child until the PTY closes on the cold restart.
IFS= read -r unused
"#,
            marker = marker.display(),
        ),
    )
    .expect("helper");
    std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    std::fs::write(
        dir.join("config/phux/config.toml"),
        format!(
            "[defaults]\nshell = \"/bin/sh\"\n\
             [restore]\non-start = false\nprogram-resume = true\n\
             [[restore.trust]]\ncommand = {:?}\n",
            helper.display(),
        ),
    )
    .expect("config");

    let mut server = start(&dir);
    phux(
        &dir,
        &[
            "new",
            "--json",
            "-s",
            "work",
            "--cwd",
            cwd.to_str().expect("UTF-8"),
        ],
    );
    // Interactive /bin/sh must remain the pane leader, not exec the helper.
    // The trailing ':' also prevents a shell's last-command exec optimization.
    let launch = format!("'{}'; :", helper.display());
    phux(&dir, &["send-keys", "work", &launch, "Enter"]);
    common::until(BUDGET, || {
        let listing = phux(&dir, &["ls", "-l"]);
        let text = String::from_utf8_lossy(&listing.stdout);
        (text.contains("resume:") && text.contains("resume-helper")).then_some(())
    })
    .expect("the signed report was accepted as a trusted direct shell child");
    let preflight = || {
        let check = hermetic::phux_with(
            &dir,
            &["doctor", "--reboot", "--json"],
            b"",
            &[("PHUX_SOCKET", dir.join("s.sock"))],
        );
        assert_eq!(
            check.status.code(),
            Some(1),
            "manual-only restore is not ready"
        );
        hermetic::json_doc(&check)
    };
    let report = preflight();
    assert_eq!(report["on_start"], false);
    assert_eq!(report["policy_current"], true);
    assert_eq!(report["panes"][0]["action"], "program");
    assert_eq!(report["panes"][0]["issue"], serde_json::Value::Null);
    assert!(!report.to_string().contains("resume-helper"));
    assert!(
        !marker.exists(),
        "preflight must not execute the resume command"
    );
    // Change the next boot's policy without changing the running server.
    let config = dir.join("config/phux/config.toml");
    let manual = std::fs::read_to_string(&config).unwrap();
    std::fs::write(
        &config,
        manual.replace("on-start = false", "on-start = true"),
    )
    .unwrap();
    assert_eq!(preflight()["policy_current"], false);
    server.sigkill();
    drop(server);

    // The first restart must restore automatically, without any client command.
    let mut server = start(&dir);
    let expected = format!("{}\n", cwd.display());
    common::until(BUDGET, || {
        (std::fs::read_to_string(&marker).ok().as_deref() == Some(expected.as_str())).then_some(())
    })
    .expect("the resumed command ran once in its reported cwd");
    let first_shell = dir.join("first-shell");
    let probe = format!("pwd -P > '{}'", first_shell.display());
    phux(&dir, &["send-keys", "work", &probe, "Enter"]);
    common::until(BUDGET, || {
        (std::fs::read_to_string(&first_shell).ok().as_deref() == Some(expected.as_str()))
            .then_some(())
    })
    .expect("the resumed command exited into a usable shell in the same cwd");
    std::fs::write(&config, manual).unwrap();
    server.sigkill();
    drop(server);

    let mut server = start(&dir);
    let dry = phux(&dir, &["restore", "--dry-run"]);
    let plan = String::from_utf8_lossy(&dry.stdout);
    assert!(
        plan.contains("shell") && !plan.contains("resume-helper"),
        "second cold restart must admit only the shell: {plan}"
    );
    phux(&dir, &["restore", "--json"]);
    let second_shell = dir.join("second-shell");
    let probe = format!("pwd -P > '{}'", second_shell.display());
    phux(&dir, &["send-keys", "work", &probe, "Enter"]);
    common::until(BUDGET, || {
        (std::fs::read_to_string(&second_shell).ok().as_deref() == Some(expected.as_str()))
            .then_some(())
    })
    .expect("the second cold restart restored a usable shell");
    assert_eq!(
        std::fs::read_to_string(&marker).expect("resume marker"),
        expected,
        "the resume command must not replay on the second cold restart"
    );
    server.sigkill();
}
