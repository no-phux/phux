//! A screen that nobody sits at, and what a program needs to be on it.
//!
//! It is another screen and not a sandbox: what runs there is the person's, and
//! reads their files. But nothing there finds the way to their own screen: not
//! by Wayland, X11, or the bus on which programs of one session know each other.

use std::fmt::Write as _;
use std::fs::{DirBuilder, File};
use std::io::{Error, ErrorKind, Result};
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::DirBuilderExt as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use phux_tile::{Program, complaints, log};
use tokio::process::Command;

use super::sway::Sway;

/// Environment, by name.
pub(crate) type Env = Vec<(String, String)>;

const LOOKS_EVERY: Duration = Duration::from_millis(10);
/// How sway says that it is there.
const READY: &str = "ready";

/// Its first input is a pipe from this program. When that breaks, whatever ended
/// this program, all that belongs to the screen ends.
const UNLESS_ALONE: &str =
    r#"exec 3<&0 </dev/null; (read -r _ <&3; kill -KILL 0) & exec 3<&-; exec "$@""#;

/// A screen that runs.
#[derive(Debug)]
pub(crate) struct Private {
    /// sway, and with it everything that runs on the screen.
    pub(crate) all: Program,
    pub(crate) sway: Sway,
    pub(crate) wayland: PathBuf,
    /// Where the bus is on which programs there know each other.
    pub(crate) bus: String,
    /// Where what runs there complains.
    pub(crate) log: File,
    /// What a program is given to be on it.
    pub(crate) env: Env,
}

fn config(home: &Path) -> String {
    let ready = home.join(READY);
    let ready = ready.display();
    // Whoever sees the screen repeats a key that is held. No key is sway's own.
    format!(
        "default_border none\ndefault_floating_border none\nfocus_on_window_activation focus\n\
         input * repeat_rate 0\nxwayland enable\n\
         exec printf '%s\\n%s\\n' \"$WAYLAND_DISPLAY\" \"$DISPLAY\" > '{ready}.new' \
         && mv '{ready}.new' '{ready}'\n"
    )
}

/// A path as the address of a bus, which has its own way to say most characters.
fn address(path: &Path) -> String {
    let mut address = "unix:path=".to_owned();
    for byte in path.as_os_str().as_bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'/' | b'.' => {
                address.push(char::from(*byte));
            }
            _ => {
                let _ = write!(address, "%{byte:02x}");
            }
        }
    }
    address
}

/// A bus for the programs of one screen. It starts none of the services of a
/// person's desktop but the one by which programs say what is in their windows:
/// a portal, a keyring or a notification belongs on their own screen.
fn bus_config(home: &Path, address: &str) -> Result<String> {
    let services = home.join("services");
    folder(&services)?;
    if let Some(says) = data_file("dbus-1/services/org.a11y.Bus.service") {
        std::fs::copy(says, services.join("org.a11y.Bus.service"))?;
    }
    let services = services.to_string_lossy();
    let services = services.replace('&', "&amp;").replace('<', "&lt;");
    Ok(format!(
        "<busconfig><type>session</type><listen>{address}</listen><auth>EXTERNAL</auth>\n\
         <servicedir>{services}</servicedir>\n\
         <policy context=\"default\"><allow send_destination=\"*\" eavesdrop=\"true\"/>\n\
         <allow eavesdrop=\"true\"/><allow own=\"*\"/></policy></busconfig>\n"
    ))
}

/// A file that this system has for all its programs.
fn data_file(name: &str) -> Option<PathBuf> {
    let folders = std::env::var_os("XDG_DATA_DIRS").filter(|all| !all.is_empty());
    let folders = folders.unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let mut files = std::env::split_paths(&folders).map(|folder| folder.join(name));
    files.find(|file| file.is_file())
}

/// Make a folder that is only this person's.
pub(crate) fn folder(at: &Path) -> Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(at)
}

fn on(home: &Path, wayland: &Path, x11: &str, bus: &str) -> Env {
    let path = |path: &Path| path.to_string_lossy().into_owned();
    let socket = path(&home.join("sway"));
    let all = [
        ("WAYLAND_DISPLAY", path(wayland)),
        ("DISPLAY", x11.to_owned()),
        ("DBUS_SESSION_BUS_ADDRESS", bus.to_owned()),
        ("SWAYSOCK", socket.clone()),
        ("I3SOCK", socket),
        // An empty one is none. Those of the person's screen may be there.
        ("XAUTHORITY", String::new()),
        ("AT_SPI_BUS_ADDRESS", String::new()),
        ("HYPRLAND_INSTANCE_SIGNATURE", String::new()),
        ("DESKTOP_STARTUP_ID", String::new()),
        ("XDG_ACTIVATION_TOKEN", String::new()),
        ("XDG_SESSION_TYPE", "wayland".to_owned()),
        ("XDG_CURRENT_DESKTOP", "sway".to_owned()),
        ("ELECTRON_OZONE_PLATFORM_HINT", "wayland".to_owned()),
        // These two say what they show only when told to.
        ("QT_LINUX_ACCESSIBILITY_ALWAYS_ON", "1".to_owned()),
        ("ACCESSIBILITY_ENABLED", "1".to_owned()),
        // Where dbus-broker is there, their bus would be one. That starts its
        // services by way of systemd, which is not in this runtime folder.
        ("ATSPI_DBUS_IMPLEMENTATION", "dbus-daemon".to_owned()),
    ];
    all.map(|(name, value)| (name.to_owned(), value)).to_vec()
}

/// Start a screen that keeps its files in `home`. It is there when this returns.
pub(crate) async fn start(home: &Path) -> Result<Private> {
    let complains = log(home)?;
    std::fs::write(home.join("config"), config(home))?;
    let socket = home.join("sway");
    let bus = address(&home.join("bus"));
    let mut command = Command::new("/bin/sh");
    // What is started by way of sway is on this screen too.
    belongs(&mut command, &on(home, Path::new(""), "", &bus));
    command
        .args(["-c", UNLESS_ALONE, "sh", "sway", "--config"])
        .arg(home.join("config"))
        // It names these two itself.
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_SOCKET")
        // Its sockets have no room in the person's folder for them. sway wants
        // the way there to be short.
        .env("XDG_RUNTIME_DIR", home)
        .env("WLR_BACKENDS", "headless")
        .env("WLR_HEADLESS_OUTPUTS", "1")
        // A computer without a graphics card has a screen too.
        .env("WLR_RENDERER", "pixman")
        .stdin(Stdio::piped())
        .stdout(complains.try_clone()?)
        .stderr(complains.try_clone()?);
    let mut all = Program::start(&mut command)?;
    let ready = until_there(&mut all, home, READY).await?;
    let ready = std::fs::read_to_string(ready)?;
    let mut lines = ready.lines();
    let wayland = home.join(lines.next().unwrap_or_default());
    let env = on(home, &wayland, lines.next().unwrap_or_default(), &bus);
    std::fs::write(home.join("bus.conf"), bus_config(home, &bus)?)?;
    let mut daemon = Command::new("dbus-daemon");
    daemon
        .args(["--nofork", "--nopidfile", "--nosyslog", "--config-file"])
        .arg(home.join("bus.conf"))
        .envs(env.iter().map(|(name, value)| (name, value)))
        .env("XDG_RUNTIME_DIR", home)
        .stdin(Stdio::null())
        .stdout(complains.try_clone()?)
        .stderr(complains.try_clone()?);
    match all.joins(&mut daemon) {
        Ok(_) => drop(until_there(&mut all, home, "bus").await?),
        // Programs run without one, and do not find another's.
        Err(why) => tracing::warn!(%why, "a screen has no bus of its own"),
    }
    Ok(Private {
        all,
        sway: Sway::at(&socket),
        wayland,
        bus,
        log: complains,
        env,
    })
}

async fn until_there(all: &mut Program, home: &Path, name: &str) -> Result<PathBuf> {
    let there = home.join(name);
    while !there.exists() {
        if all.child().try_wait()?.is_some() {
            return Err(Error::other(why_ended(home)));
        }
        tokio::time::sleep(LOOKS_EVERY).await;
    }
    Ok(there)
}

/// Why sway went away, in its own words.
fn why_ended(home: &Path) -> String {
    let said = complaints(home);
    if said.contains("sway: not found") {
        return "a program with windows needs sway, which is not on this computer".to_owned();
    }
    let mut errors = said.lines().rev().filter(|line| line.contains("[ERROR]"));
    let last = errors.next().and_then(|line| line.rsplit("] ").next());
    format!(
        "its screen ended: {}",
        last.unwrap_or("sway did not say why")
    )
}

/// The program `argv` on that screen.
pub(crate) fn program(argv: &[String], env: &Env) -> Result<Command> {
    let (name, more) = argv.split_first().ok_or(ErrorKind::InvalidInput)?;
    let mut command = Command::new(name);
    command.args(more);
    belongs(&mut command, env);
    Ok(command)
}

/// What runs here belongs to this server and this screen, whatever the server
/// was started in.
fn belongs(command: &mut Command, env: &Env) {
    for (name, _) in std::env::vars_os() {
        if name.as_encoded_bytes().starts_with(b"PHUX_") {
            command.env_remove(name);
        }
    }
    command.envs(env.iter().map(|(name, value)| (name, value)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_an_address_whatever_is_in_it() {
        let path = Path::new("/run/user 1/%2F,a;b/bus");
        let address = address(path);
        assert_eq!(address, "unix:path=/run/user%201/%252F%2ca%3bb/bus");
    }
}
