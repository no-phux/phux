//! `phux creator run`: a program behind the real door.

use std::io::Write as _;
use std::os::unix::process::ExitStatusExt as _;
use std::path::Path;
use std::process::{Child, Command, Stdio};

use phux_client_core::blocks::LeftWhy;
use phux_core::block::Outcome;

use crate::client::Client;
use crate::creators::{declaration, named, register};
use crate::life::session;
use crate::server::{Server, until};

fn phux() -> std::path::PathBuf {
    std::env::var_os("CARGO_BIN_EXE_phux")
        .expect("cargo says where it built phux")
        .into()
}

/// Keeps its proof and announces one room. Each line is an external printf:
/// a shell builtin would buffer it, and the socket is not a terminal.
const SCRIPT: &str = r#"#!/bin/sh
proof_file=$1
count_file=$2
decl=$3
if [ -s "$proof_file" ]; then
  proof=$(cat "$proof_file")
  /usr/bin/printf '%s\n' "{\"type\":\"creator_register\",\"declaration\":$decl,\"proof\":\"$proof\"}"
else
  /usr/bin/printf '%s\n' "{\"type\":\"creator_register\",\"declaration\":$decl}"
fi
while IFS= read -r line; do
  case "$line" in
    *creator_ready*)
      proof=$(printf '%s\n' "$line" | sed -n 's/.*"proof":"\([^"]*\)".*/\1/p')
      printf '%s\n' "$proof" > "$proof_file"
      chmod 600 "$proof_file"
      gen=$(printf '%s\n' "$line" | sed -n 's/.*"generation":\([0-9][0-9]*\).*/\1/p')
      /usr/bin/printf '%s\n' "{\"type\":\"block_announce\",\"generation\":$gen,\"announce\":{\"external\":\"r-81\",\"flavor\":\"room\",\"name\":\"Release plan\",\"session\":\"work\"}}"
      /usr/bin/printf '%s\n' "{\"type\":\"list_done\",\"generation\":$gen}"
      n=0
      [ -f "$count_file" ] && n=$(cat "$count_file")
      printf '%s\n' "$((n + 1))" > "$count_file"
      ;;
  esac
done
"#;

fn write_script(path: &Path) {
    let mut file = std::fs::File::create(path).unwrap();
    file.write_all(SCRIPT.as_bytes()).unwrap();
    drop(file);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

struct Run {
    child: Child,
}

impl Run {
    fn start(server: &Server, program: &Path, args: &[&str]) -> Self {
        let mut command = Command::new(phux());
        command
            .env_clear()
            .env("HOME", server.home.path())
            .env("PATH", "/usr/bin:/bin:/run/current-system/sw/bin")
            .arg("--socket")
            .arg(server.socket())
            .args(["creator", "run", "--"])
            .arg(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit());
        Self {
            child: command.spawn().unwrap(),
        }
    }

    fn signal(&self, signal: i32) {
        let pid = i32::try_from(self.child.id()).unwrap();
        // SAFETY: a child of this process that nobody has waited for.
        #[allow(unsafe_code, reason = "kill(2) on our own child")]
        let sent = unsafe { libc::kill(pid, signal) };
        assert_eq!(sent, 0);
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

#[test]
fn creator_run_comes_back_with_the_same_block() {
    let mut server = Server::new();
    let mut client = Client::new(&server.socket());
    let _ = session(&mut client, "work");
    let dir = server.home.path();
    let script_path = dir.join("creator.sh");
    write_script(&script_path);
    let proof = dir.join("proof");
    let count = dir.join("count");
    let decl = declaration("acme.rooms").to_string();
    let run = Run::start(
        &server,
        Path::new("sh"),
        &[
            script_path.to_str().unwrap(),
            proof.to_str().unwrap(),
            count.to_str().unwrap(),
            &decl,
        ],
    );
    until("the program registered", || {
        std::fs::read_to_string(&count)
            .ok()
            .filter(|n| n.trim() == "1")
    });
    client.until("the room", |client| named(client, "Release plan").is_some());
    let key = named(&client, "Release plan").unwrap().key;

    server.restart();
    until("the program ran again", || {
        std::fs::read_to_string(&count)
            .ok()
            .filter(|n| n.trim() == "2")
    });
    let mut client = Client::new(&server.socket());
    let view = client.host_view();
    let work = view
        .sessions
        .iter()
        .find(|line| line.session.name == "work")
        .unwrap();
    client.watch(crate::client::same(&work.session.key));
    client.until("the same room", |client| {
        named(client, "Release plan").is_some_and(|block| block.key == key)
    });
    drop(run);
}

/// Writes `block_ended` and exits in the same process, so the last bytes are
/// still in the pipe when the program is gone.
const ENDS: &str = r#"#!/bin/sh
decl=$1
/usr/bin/printf '%s\n' "{\"type\":\"creator_register\",\"declaration\":$decl}"
gen=
while IFS= read -r line; do
  case "$line" in
    *creator_ready*)
      gen=$(printf '%s\n' "$line" | sed -n 's/.*"generation":\([0-9][0-9]*\).*/\1/p')
      /usr/bin/printf '%s\n' "{\"type\":\"block_announce\",\"generation\":$gen,\"announce\":{\"external\":\"r-81\",\"flavor\":\"room\",\"name\":\"Release plan\",\"session\":\"work\"}}"
      /usr/bin/printf '%s\n' "{\"type\":\"list_done\",\"generation\":$gen}"
      ;;
    *block_announced*)
      block=$(printf '%s\n' "$line" | sed -n 's/.*"block":"\([^"]*\)".*/\1/p')
      run=$(printf '%s\n' "$line" | sed -n 's/.*"run":\([0-9][0-9]*\).*/\1/p')
      ended="{\"type\":\"block_ended\",\"block\":\"$block\",\"run\":$run,\"generation\":$gen,\"outcome\":{\"exited\":{\"code\":7}}}"
      exec /usr/bin/python3 -c 'import os,sys; os.write(1, (sys.argv[1] + "\n").encode()); os._exit(0)' "$ended"
      ;;
  esac
done
"#;

#[test]
fn creator_run_keeps_a_block_ended_written_as_the_program_exits() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let _ = session(&mut client, "work");
    let script_path = server.home.path().join("ends.sh");
    std::fs::write(&script_path, ENDS).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let decl = declaration("acme.rooms").to_string();
    let run = Run::start(
        &server,
        Path::new("sh"),
        &[script_path.to_str().unwrap(), &decl],
    );
    client.until("the block ended", |client| {
        let Some(view) = client.mirror.view() else {
            return false;
        };
        view.left().iter().any(|left| {
            left.name.as_deref() == Some("Release plan")
                && matches!(
                    left.why.known(),
                    Some(LeftWhy::Ended { outcome })
                        if outcome.known() == Some(&Outcome::Exited { code: 7 })
                )
        })
    });
    drop(run);
}

#[test]
fn creator_run_stops_when_the_server_lets_the_program_go() {
    let server = Server::new();
    let output = Command::new(phux())
        .env_clear()
        .env("HOME", server.home.path())
        .env("PATH", "/usr/bin:/bin:/run/current-system/sw/bin")
        .arg("--socket")
        .arg(server.socket())
        .args([
            "creator",
            "run",
            "--",
            "sh",
            "-c",
            "printf '%s\\n' '{\"type\":\"creator_register\",\"declaration\":{\"name\":\"phux.rooms\"}}'; exec tail -f /dev/null",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("let this program go: "), "{said}");
}

/// Saves its proof, then stays up without reading, so a closed connection is
/// not also the program exiting.
const HOLD: &str = r#"#!/bin/sh
proof_file=$1
decl=$2
/usr/bin/printf '%s\n' "{\"type\":\"creator_register\",\"declaration\":$decl}"
while IFS= read -r line; do
  case "$line" in
    *creator_ready*)
      proof=$(printf '%s\n' "$line" | sed -n 's/.*"proof":"\([^"]*\)".*/\1/p')
      printf '%s\n' "$proof" > "$proof_file"
      exec tail -f /dev/null
      ;;
  esac
done
"#;

#[test]
fn creator_run_stops_when_replaced() {
    let server = Server::new();
    let dir = server.home.path();
    let script_path = dir.join("hold.sh");
    std::fs::write(&script_path, HOLD).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let proof = dir.join("proof");
    let decl = declaration("acme.rooms").to_string();
    let mut run = Run::start(
        &server,
        Path::new("sh"),
        &[
            script_path.to_str().unwrap(),
            proof.to_str().unwrap(),
            &decl,
        ],
    );
    let saved = until("the proof", || {
        std::fs::read_to_string(&proof)
            .ok()
            .map(|proof| proof.trim().to_owned())
            .filter(|proof| !proof.is_empty())
    });
    let mut other = std::os::unix::net::UnixStream::connect(server.socket()).unwrap();
    let line = format!("{}\n", register("acme.rooms", Some(&saved)));
    std::io::Write::write_all(&mut other, line.as_bytes()).unwrap();
    let status = until("the command ends", || run.child.try_wait().unwrap());
    assert_eq!(status.code(), Some(1));
}

#[test]
fn creator_run_returns_the_programs_exit_code() {
    let server = Server::new();
    let status = Command::new(phux())
        .env_clear()
        .env("HOME", server.home.path())
        .env("PATH", "/usr/bin:/bin:/run/current-system/sw/bin")
        .arg("--socket")
        .arg(server.socket())
        .args(["creator", "run", "--", "sh", "-c", "exit 42"])
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(42));
}

#[test]
fn creator_run_stops_on_term() {
    let server = Server::new();
    let marker = server.home.path().join("started");
    let script_path = server.home.path().join("wait.sh");
    let body = format!(
        "#!/bin/sh\nprintf started > '{}'\nread line\n",
        marker.display()
    );
    std::fs::write(&script_path, body).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut run = Run::start(&server, Path::new("sh"), &[script_path.to_str().unwrap()]);
    until("the program started", || {
        std::fs::read_to_string(&marker).ok()
    });
    run.signal(libc::SIGTERM);
    let status = until("the command ends", || run.child.try_wait().unwrap());
    assert_eq!(status.signal(), None);
    assert_eq!(status.code(), Some(128 + libc::SIGTERM));
}

/// A shell ends before the rest of what it runs does, and a terminal that is
/// closed tells only the command.
#[test]
fn what_the_program_started_ends_with_it() {
    for signal in [libc::SIGTERM, libc::SIGHUP] {
        let server = Server::new();
        let helper = server.home.path().join("helper");
        let script = format!("sleep 300 & echo $! > '{}'; read line", helper.display());
        let mut run = Run::start(&server, Path::new("sh"), &["-c", &script]);
        let pid = until("the helper", || {
            let written = std::fs::read_to_string(&helper).ok()?;
            written.trim().parse().ok()
        });
        run.signal(signal);
        let ended = until("the command ends", || run.child.try_wait().unwrap());
        assert_eq!(ended.code(), Some(128 + signal));
        let helper = nix::unistd::Pid::from_raw(pid);
        until("the helper ends", || {
            nix::sys::signal::kill(helper, None).is_err().then_some(())
        });
    }
}

/// `nohup phux creator run` outlives its terminal, as anything under `nohup`.
#[test]
fn creator_run_goes_on_under_nohup() {
    let server = Server::new();
    let started = server.home.path().join("started");
    let script = format!(
        "trap '' HUP; exec \"$0\" --socket \"$1\" creator run -- sh -c '{}'",
        "echo x > \"$HOME/started\"; read line"
    );
    let mut command = Command::new("sh");
    command
        .env_clear()
        .env("HOME", server.home.path())
        .env("PATH", "/usr/bin:/bin:/run/current-system/sw/bin")
        .args(["-c", &script])
        .arg(phux())
        .arg(server.socket())
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    let mut run = Run {
        child: command.spawn().unwrap(),
    };
    until("the program started", || started.exists().then_some(()));
    run.signal(libc::SIGHUP);
    run.signal(libc::SIGTERM);
    let ended = until("the command ends", || run.child.try_wait().unwrap());
    assert_eq!(ended.code(), Some(128 + libc::SIGTERM));
}

#[test]
fn creator_run_ends_where_no_server_can_come_back() {
    let mut server = Server::new();
    let started = server.home.path().join("started");
    let script = format!("echo > '{}'; exec cat", started.display());
    let mut run = Run::start(&server, Path::new("sh"), &["-c", &script]);
    until("the program started", || started.exists().then_some(()));
    server.end();
    std::fs::remove_dir_all(server.dir()).unwrap();
    let status = until("the command ends", || run.child.try_wait().unwrap());
    assert_eq!(status.code(), Some(1));
}
