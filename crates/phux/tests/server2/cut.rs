//! A person who is attached while a signal, the network or the other computer
//! ends it. Whatever does, the terminal is given back.

use std::error::Error;
use std::process::Command;

use portable_pty::CommandBuilder;
use rustix::process::{Pid, Signal, kill_process};

use crate::box_there::Any;
use crate::desk::{Desk, cells};
use crate::devices::dials;
use crate::line::Computer;
use crate::phone::Paired;
use crate::server::{runs, until};

type Tested = Result<(), Box<dyn Error>>;

const ENTERS: &str = "\x1b[?1049h";
const LEAVES: &str = "\x1b[?1049l";
/// What ssh says of a computer that has another key than before.
const CHANGED: &str = "@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@\n\
    @    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @\n\
    @@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@\n\
    Host key verification failed.\n";

/// Run it at a terminal.
fn sits(command: &Command) -> Desk {
    let mut same = CommandBuilder::new(command.get_program());
    same.env_clear();
    for (name, value) in command.get_envs() {
        same.env(name, value.unwrap_or_default());
    }
    same.env("TERM", "xterm-256color");
    same.cwd(command.get_current_dir().unwrap());
    same.args(command.get_args());
    Desk::of(same, cells(100, 24))
}

/// Right after it took the terminal, and once all is drawn.
#[test]
fn a_signal_gives_the_terminal_back() {
    let here = Any::start(2);
    here.does(&["new", "--json", "-s", "work", "--", "/bin/sh"]);
    for signal in [Signal::TERM, Signal::HUP, Signal::INT] {
        for is_drawn in [false, false, true] {
            let mut desk = here.at_a_terminal(&["attach", "work"]);
            if is_drawn {
                desk.runs("clear; echo $((40+2))", "42");
            } else {
                until("it begins", || desk.was_written(ENTERS).then_some(()));
            }
            desk.signals(signal);
            until("it ends", || desk.child.try_wait().unwrap());
            assert!(desk.is_cooked(), "{signal:?}");
            until("all is given back", || {
                desk.was_written(LEAVES).then_some(())
            });
        }
    }
    // Only the client ended.
    here.does(&["snapshot", "work"]);
}

/// A computer that is reached over ssh, whose links are written down.
fn over_ssh() -> Result<(Any, Any), Box<dyn Error>> {
    let (near, far) = (Any::start(2), Any::start(2));
    near.adds(&far);
    far.does(&["new", "--json", "-s", "work", "--", "/bin/sh"]);
    let ssh = near.home().join("ssh");
    let home = near.home().display();
    // The process that is written down is the link itself, not its shell.
    let text = std::fs::read_to_string(&ssh)?.replace("\"$*\"\n", "\"exec $*\"\n");
    let text = text.replace(
        "exec env",
        &format!(
            "[ -f '{home}/refusal' ] && {{ cat '{home}/refusal' >&2; exit 255; }}\n\
             echo $$ >> '{home}/links'\nexec env"
        ),
    );
    std::fs::write(&ssh, text)?;
    Ok((near, far))
}

fn cuts(near: &Any) -> Tested {
    let links = std::fs::read_to_string(near.home().join("links"))?;
    let links: Result<Vec<u32>, _> = links.lines().map(str::parse).collect();
    let mut cut = 0;
    for link in links? {
        // One that ended may have left its number to someone else.
        let args = Command::new("ps")
            .args(["-o", "args=", "-p", &link.to_string()])
            .output()?;
        if runs(link) && String::from_utf8(args.stdout)?.contains("phux") {
            let link = Pid::from_raw(link.try_into()?).ok_or("no process")?;
            kill_process(link, Signal::KILL)?;
            cut += 1;
        }
    }
    assert!(cut > 0, "there is no link: {}", near.ran_there());
    Ok(())
}

#[test]
fn a_link_that_breaks_is_made_again() -> Tested {
    let (near, _far) = over_ssh()?;
    let mut desk = near.at_a_terminal(&["attach", "box/work"]);
    desk.runs("kept=$((6*7000)); clear; echo a$kept", "a42000");
    for n in 1..4 {
        cuts(&near)?;
        // What is typed before it is back may be lost, and says so.
        until("the same shell", || {
            desk.types(format!("clear; echo b$((kept+{n}))\r").as_bytes());
            let shown = format!("b{}", 42_000 + n);
            desk.screen()
                .iter()
                .any(|line| line.trim_end() == shown)
                .then_some(())
        });
    }
    desk.detaches();
    Ok(())
}

#[test]
fn a_computer_with_another_key_is_not_shown() -> Tested {
    let (near, _far) = over_ssh()?;
    std::fs::write(near.home().join("refusal"), CHANGED)?;
    let mut desk = near.at_a_terminal(&["attach", "box/work"]);
    desk.shows("IDENTIFICATION HAS CHANGED");
    let status = until("it ends", || desk.child.try_wait().unwrap());
    assert!(!status.success(), "{status:?}");
    assert!(desk.is_cooked() && !desk.was_written(ENTERS));
    Ok(())
}

#[test]
fn who_is_not_let_in_hears_why_at_a_terminal() -> Tested {
    let mut paired = Paired::at(Computer::socket, |_| {
        Ok("inventory,observe,create,bind,input,signal@global".to_owned())
    })?;
    let here = &paired.here;
    let config = here.home.path().join(".config/phux/config.toml");
    let endpoint = format!("quic://{}", paired.quic);
    dials(&config, "near", &endpoint, &paired.trust)?;
    let wrong = "ab".repeat(32);
    let token = here.home.path().join("wrong");
    std::fs::write(&token, &wrong)?;
    for (name, key, value) in [
        ("badtoken", "token-file", token.to_str().ok_or("no text")?),
        ("badserver", "cert-fingerprint", &wrong),
    ] {
        let lines = paired.trust.lines().map(|line| {
            if line.starts_with(key) {
                format!("{key} = \"{value}\"\n")
            } else {
                format!("{line}\n")
            }
        });
        dials(&config, name, &endpoint, &lines.collect::<String>())?;
        let mut desk = sits(&here.command(&["attach", &format!("{name}/work")]));
        let status = until("it ends", || desk.child.try_wait().unwrap());
        assert!(!status.success(), "{name}");
        assert!(!desk.was_written("$ "), "{name}");
    }

    paired.here.stops()?;
    paired.server.wait()?;
    Ok(())
}
