//! `phux agent display run -- CMD`: run CMD in this pane with a private
//! display that starts only when a GUI app first connects
//! (`docs/private-displays.md`).
//!
//! CMD gets `WAYLAND_DISPLAY` and `DISPLAY` set to sockets this helper
//! listens on, and no Hyprland variables, so nothing it starts can reach the
//! user's screen. The first connection starts a private headless sway and
//! mirrors it under this pane; every connection is then relayed to sway (X11
//! ones to its Xwayland), file descriptors included. CMD keeps the terminal: its exit is the
//! helper's, and the display ends with it.

use std::io::{IoSlice, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd as _, BorrowedFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, recvmsg, sendmsg,
};

use super::app_display::{USER_SESSION, private_dir, start_sway, stop_sway};
use super::surface::Frames;
use super::surface_mirror;
use crate::cli::cli_runtime;
use crate::exit_codes::{EXIT_FAILURE, EXIT_USAGE};
use crate::json_err;

/// The most descriptors one Wayland message carries (libwayland's limit).
const MAX_FDS: usize = 28;
const STARTUP: Duration = Duration::from_secs(30);

/// How `phux agent display run` was asked to run.
#[derive(Debug)]
pub struct DisplayRun<'a> {
    /// The command and its arguments; the user's shell when empty.
    pub command: &'a [String],
    /// Milliseconds between captures (the mirror's default when absent).
    pub interval: Option<u64>,
    /// How the surface's frames are encoded.
    pub frames: Frames,
    pub socket: Option<PathBuf>,
}

/// The running display, for whoever ends the helper to stop.
struct Display {
    sway: Child,
    dir: PathBuf,
    /// The sockets relayed connections dial: sway's, and its Xwayland's.
    targets: Targets,
}

#[derive(Clone)]
struct Targets {
    wayland: PathBuf,
    x11: Option<PathBuf>,
}

/// Which of the helper's sockets a connection came in on.
#[derive(Clone, Copy)]
enum Protocol {
    Wayland,
    X11,
}

static DISPLAY: Mutex<Option<Display>> = Mutex::new(None);
static DIR: Mutex<Option<PathBuf>> = Mutex::new(None);
static CHILD_PID: Mutex<Option<u32>> = Mutex::new(None);
/// The mirror to start with the display; taken by the first connection.
static MIRROR: Mutex<Option<Mirror>> = Mutex::new(None);
/// The X display number this helper holds a lock and socket for.
static X11_NUMBER: Mutex<Option<u32>> = Mutex::new(None);

/// Run the command with a lazily started private display until it exits.
pub fn run(run: DisplayRun<'_>) -> ExitCode {
    if crate::cli::own_terminal_id().is_none() {
        return fail(
            "not running in a phux pane",
            "run `phux spawn --display`, or run this inside a pane",
            EXIT_USAGE,
        );
    }
    let dir = std::env::temp_dir().join(format!("phux-display-{}", std::process::id()));
    if let Err(message) = private_dir(&dir) {
        return fail(&message, "check the temp directory", EXIT_FAILURE);
    }
    *DIR.lock().unwrap_or_else(PoisonError::into_inner) = Some(dir.clone());
    let path = dir.join("wayland-phux");
    let listener = match UnixListener::bind(&path) {
        Ok(listener) => listener,
        Err(err) => {
            teardown();
            return fail(
                &format!("could not listen on {}: {err}", path.display()),
                "retry",
                EXIT_FAILURE,
            );
        }
    };
    // ponytail: X11 is optional; without a free number CMD gets Wayland only.
    let x11 = claim_x11()
        .inspect_err(|message| warn!("no X11 display for this pane: {message}"))
        .ok();
    if let Err(message) = end_on_hangup() {
        teardown();
        return fail(&message, "retry", EXIT_FAILURE);
    }
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_owned());
    let argv = if run.command.is_empty() {
        std::slice::from_ref(&shell)
    } else {
        run.command
    };
    let mut child = match command(argv, &path, x11.as_ref().map(|x| x.0)).spawn() {
        Ok(child) => child,
        Err(err) => {
            teardown();
            return fail(
                &format!("could not start {}: {err}", argv[0]),
                "check the command",
                EXIT_USAGE,
            );
        }
    };
    *CHILD_PID.lock().unwrap_or_else(PoisonError::into_inner) = Some(child.id());
    *MIRROR.lock().unwrap_or_else(PoisonError::into_inner) = Some(Mirror {
        interval: run.interval,
        frames: run.frames,
        socket: run.socket,
    });
    let sway_dir = dir.join("sway");
    if let Some((_, x_listener)) = x11 {
        let sway_dir = sway_dir.clone();
        std::thread::spawn(move || serve(&x_listener, &sway_dir, Protocol::X11));
    }
    std::thread::spawn(move || serve(&listener, &sway_dir, Protocol::Wayland));
    let status = child.wait();
    teardown();
    match status.ok().and_then(|status| status.code()) {
        Some(0) => ExitCode::SUCCESS,
        Some(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        None => ExitCode::from(1),
    }
}

/// CMD, aimed at the private display and away from the user's session.
pub(super) fn command(argv: &[String], wayland: &Path, x11: Option<u32>) -> Command {
    let mut command = Command::new(&argv[0]);
    command.args(&argv[1..]);
    for key in USER_SESSION {
        command.env_remove(key);
    }
    command
        .env("WAYLAND_DISPLAY", wayland)
        .env("XDG_SESSION_TYPE", "wayland")
        // Electron picks X11 unless told; Wayland skips the Xwayland hop.
        .env("ELECTRON_OZONE_PLATFORM_HINT", "wayland");
    if let Some(number) = x11 {
        command.env("DISPLAY", format!(":{number}"));
    }
    command
}

/// Hold a free X display number: its lock file, and a listener on its
/// socket that only this user may connect to.
fn claim_x11() -> Result<(u32, UnixListener), String> {
    use std::io::Write as _;
    use std::os::unix::fs::PermissionsExt as _;
    // Above the numbers sessions and their Xwayland usually take.
    for number in 20..100 {
        let lock = PathBuf::from(format!("/tmp/.X{number}-lock"));
        let Ok(mut file) = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock)
        else {
            continue;
        };
        let _ = writeln!(file, "{:>10}", std::process::id());
        let path = x11_socket(number);
        match UnixListener::bind(&path) {
            Ok(listener) => {
                // ponytail: bind then chmod leaves a moment of default mode.
                let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700));
                *X11_NUMBER.lock().unwrap_or_else(PoisonError::into_inner) = Some(number);
                return Ok((number, listener));
            }
            Err(_) => {
                let _ = std::fs::remove_file(&lock);
            }
        }
    }
    Err("every X display number from :20 to :99 is taken".to_owned())
}

fn x11_socket(number: u32) -> PathBuf {
    PathBuf::from(format!("/tmp/.X11-unix/X{number}"))
}

/// The socket of an X `DISPLAY` such as `:3` or `:3.0`.
fn x11_target(display: &str) -> Option<PathBuf> {
    let number = display.strip_prefix(':')?.split('.').next()?.parse().ok()?;
    Some(x11_socket(number))
}

/// What the display's mirror shares.
struct Mirror {
    interval: Option<u64>,
    frames: Frames,
    socket: Option<PathBuf>,
}

/// Accept GUI connections; start the display on the first, then relay each.
fn serve(listener: &UnixListener, sway_dir: &Path, protocol: Protocol) {
    for client in listener.incoming() {
        let Ok(client) = client else { continue };
        let targets = match ensure_display(sway_dir) {
            Ok(targets) => targets,
            Err(message) => {
                warn!("{message}");
                continue;
            }
        };
        let target = match protocol {
            Protocol::Wayland => targets.wayland,
            Protocol::X11 => {
                let Some(x11) = targets.x11 else {
                    warn!("the private display has no Xwayland");
                    continue;
                };
                x11
            }
        };
        match UnixStream::connect(&target) {
            Ok(server) => relay(client, server),
            Err(err) => warn!("the private display did not answer: {err}"),
        }
    }
}

/// The running display's sockets, starting it (and its mirror) first if needed.
fn ensure_display(sway_dir: &Path) -> Result<Targets, String> {
    let mut guard = DISPLAY.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(display) = guard.as_ref() {
        return Ok(display.targets.clone());
    }
    let (sway, env) = start_sway(sway_dir, STARTUP)?;
    let var = |key: &str| {
        env.iter()
            .find_map(|(k, v)| (*k == key).then_some(v.as_str()))
    };
    let targets = Targets {
        wayland: var("WAYLAND_DISPLAY")
            .map(PathBuf::from)
            .ok_or("the private display has no socket")?,
        x11: var("DISPLAY").and_then(x11_target),
    };
    outln!("a GUI app connected: started a private display");
    super::surface_grim::pin_session_env(env);
    let mirror = MIRROR.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some(m) = mirror {
        std::thread::spawn(move || {
            surface_mirror::run_mirror(surface_mirror::MirrorArgs {
                window: "display",
                window_id: None,
                pane: None,
                interval_ms: m.interval.unwrap_or(1000),
                frames: m.frames,
                dry_run_input: false,
                json: false,
                socket: m.socket,
            })
        });
    }
    *guard = Some(Display {
        sway,
        dir: sway_dir.to_owned(),
        targets: targets.clone(),
    });
    drop(guard);
    Ok(targets)
}

/// Copy both ways between a client and the display until either closes.
fn relay(client: UnixStream, server: UnixStream) {
    let (Ok(client2), Ok(server2)) = (client.try_clone(), server.try_clone()) else {
        return;
    };
    std::thread::spawn(move || pump(&client, &server));
    std::thread::spawn(move || pump(&server2, &client2));
}

/// Forward bytes and the descriptors that ride with them from `from` to
/// `to`, in order, until `from` closes; then close `to` for writing.
pub(super) fn pump(from: &UnixStream, to: &UnixStream) {
    let mut buf = [0u8; 4096];
    loop {
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(MAX_FDS))];
        let mut control = RecvAncillaryBuffer::new(&mut space);
        let read = recvmsg(
            from,
            &mut [IoSliceMut::new(&mut buf)],
            &mut control,
            RecvFlags::CMSG_CLOEXEC,
        );
        let bytes = match read {
            Ok(msg) => msg.bytes,
            Err(rustix::io::Errno::INTR) => continue,
            Err(_) => break,
        };
        let fds: Vec<OwnedFd> = control
            .drain()
            .filter_map(|msg| match msg {
                RecvAncillaryMessage::ScmRights(fds) => Some(fds.collect::<Vec<_>>()),
                _ => None,
            })
            .flatten()
            .collect();
        if bytes == 0 || !send(to, &buf[..bytes], &fds) {
            break;
        }
    }
    let _ = to.shutdown(std::net::Shutdown::Write);
}

/// Send all of `bytes`, with `fds` beside the first part.
fn send(to: &UnixStream, bytes: &[u8], fds: &[OwnedFd]) -> bool {
    let fds: Vec<BorrowedFd<'_>> = fds.iter().map(|fd| fd.as_fd()).collect();
    let mut sent = 0;
    while sent < bytes.len() {
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(MAX_FDS))];
        let mut control = SendAncillaryBuffer::new(&mut space);
        if sent == 0 && !fds.is_empty() {
            control.push(SendAncillaryMessage::ScmRights(&fds));
        }
        match sendmsg(
            to,
            &[IoSlice::new(&bytes[sent..])],
            &mut control,
            SendFlags::NOSIGNAL,
        ) {
            Ok(n) => sent += n,
            Err(rustix::io::Errno::INTR) => {}
            Err(_) => return false,
        }
    }
    true
}

/// End the display and remove the helper's directory.
fn teardown() {
    let display = DISPLAY
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    if let Some(mut display) = display {
        stop_sway(&mut display.sway, &display.dir);
    }
    let dir = DIR.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some(dir) = dir {
        let _ = std::fs::remove_dir_all(dir);
    }
    let x11 = X11_NUMBER
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    if let Some(number) = x11 {
        let _ = std::fs::remove_file(x11_socket(number));
        let _ = std::fs::remove_file(format!("/tmp/.X{number}-lock"));
    }
}

/// On `SIGHUP` or `SIGTERM` (the pane killed), end CMD and the display.
/// `SIGINT` is CMD's to handle: the helper ignores it.
fn end_on_hangup() -> Result<(), String> {
    use tokio::signal::unix::{SignalKind, signal};
    let rt = cli_runtime().map_err(|_| "no runtime for signals".to_owned())?;
    let mut signals = {
        let _entered = rt.enter();
        [
            SignalKind::hangup(),
            SignalKind::terminate(),
            SignalKind::interrupt(),
        ]
        .map(signal)
        .into_iter()
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| format!("could not watch for signals: {err}"))?
    };
    std::thread::spawn(move || {
        rt.block_on(async {
            let [hup, term, int] = signals.as_mut_slice() else {
                return;
            };
            loop {
                tokio::select! {
                    _ = hup.recv() => break,
                    _ = term.recv() => break,
                    _ = int.recv() => {}
                }
            }
        });
        let child = *CHILD_PID.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(pid) = child
            .and_then(|pid| i32::try_from(pid).ok())
            .and_then(rustix::process::Pid::from_raw)
        {
            let _ = rustix::process::kill_process(pid, rustix::process::Signal::TERM);
        }
        teardown();
        std::process::exit(0);
    });
    Ok(())
}

fn fail(message: &str, hint: &str, code: u8) -> ExitCode {
    json_err::Refusal::new(json_err::codes::WORKLOAD, message, hint, code).emit(false)
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};

    use super::*;

    #[test]
    fn a_relay_carries_bytes_and_descriptors_in_order() -> Result<(), Box<dyn std::error::Error>> {
        let (client, near) = UnixStream::pair()?;
        let (far, server) = UnixStream::pair()?;
        let worker = std::thread::spawn(move || pump(&near, &far));
        // A descriptor rides with the first message, as a keymap or a
        // buffer does in Wayland.
        let file = tempfile::tempfile()?;
        let mut message = file.try_clone()?;
        message.write_all(b"pixels")?;
        let owned = OwnedFd::from(file);
        assert!(send(&client, b"first", std::slice::from_ref(&owned)));
        assert!(send(&client, b"second", &[]));
        drop(client);
        worker.join().map_err(|_| "the relay panicked")?;
        let mut got = Vec::new();
        let mut buf = [0u8; 64];
        let mut fds = Vec::new();
        loop {
            let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(MAX_FDS))];
            let mut control = RecvAncillaryBuffer::new(&mut space);
            let msg = recvmsg(
                &server,
                &mut [IoSliceMut::new(&mut buf)],
                &mut control,
                RecvFlags::empty(),
            )?;
            for item in control.drain() {
                if let RecvAncillaryMessage::ScmRights(more) = item {
                    fds.extend(more);
                }
            }
            if msg.bytes == 0 {
                break;
            }
            got.extend_from_slice(&buf[..msg.bytes]);
        }
        assert_eq!(got, b"firstsecond");
        assert_eq!(fds.len(), 1);
        let mut relayed = std::fs::File::from(fds.pop().ok_or("no descriptor")?);
        let mut text = String::new();
        std::io::Seek::rewind(&mut relayed)?;
        relayed.read_to_string(&mut text)?;
        assert_eq!(text, "pixels");
        Ok(())
    }

    #[test]
    fn the_command_sees_only_the_private_display() {
        let command = command(&["env".into()], Path::new("/tmp/d/wayland-phux"), Some(42));
        let envs: Vec<_> = command
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.map(|v| v.to_string_lossy().into_owned()),
                )
            })
            .collect();
        for key in USER_SESSION
            .iter()
            .filter(|k| !matches!(**k, "WAYLAND_DISPLAY" | "DISPLAY"))
        {
            assert!(
                envs.contains(&((*key).to_owned(), None)),
                "{key} not removed"
            );
        }
        assert!(envs.contains(&("WAYLAND_DISPLAY".into(), Some("/tmp/d/wayland-phux".into()))));
        assert!(envs.contains(&("DISPLAY".into(), Some(":42".into()))));
    }

    #[test]
    fn an_x_display_names_its_socket() {
        assert_eq!(x11_target(":3"), Some(PathBuf::from("/tmp/.X11-unix/X3")));
        assert_eq!(
            x11_target(":12.0"),
            Some(PathBuf::from("/tmp/.X11-unix/X12"))
        );
        assert_eq!(x11_target("host:3"), None);
        assert_eq!(x11_target(""), None);
    }
}
