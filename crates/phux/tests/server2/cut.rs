//! A person who is attached while a signal, the network or the other computer
//! ends it. Whatever does, the terminal is given back.

use std::error::Error;
use std::process::Command;
use std::time::Duration;

use rustix::process::{Pid, Signal, kill_process};

use crate::box_there::{Any, adds_up};
use crate::common::PtyAttach;
use crate::devices::dials;
use crate::line::Computer;
use crate::phone::Paired;
use crate::server::{SOON, runs, until};

type Tested = Result<(), Box<dyn Error>>;

const ENTERS: &str = "\x1b[?1049h";
const LEAVES: &str = "\x1b[?1049l";
/// What ssh says of a computer that has another key than before.
const CHANGED: &str = "@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@\n\
    @    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @\n\
    @@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@\n\
    Host key verification failed.\n";

fn was_written(person: &PtyAttach, text: &str) -> bool {
    String::from_utf8_lossy(&person.transcript()).contains(text)
}

/// Right after it took the terminal, and once all is drawn.
#[test]
#[ignore = "needs the terminal client; a judge of `just blood-tui-check`"]
fn a_signal_gives_the_terminal_back() {
    let here = Any::start(2);
    here.does(&["new", "--json", "-s", "work", "--", "/bin/sh"]);
    for signal in [Signal::TERM, Signal::HUP, Signal::INT] {
        for is_drawn in [false, false, true] {
            let mut person = here.at_a_terminal("attach", &["work"]);
            if is_drawn {
                person.send(b"echo is-$((40+2))\r");
                person.await_painted(&["is-42"], SOON);
            } else {
                until("it begins", || was_written(&person, ENTERS).then_some(()));
            }
            person.signal(signal.as_raw());
            person.wait_exit(SOON);
            assert!(person.terminal_is_cooked(), "{signal:?}");
            until("all is given back", || {
                was_written(&person, LEAVES).then_some(())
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

/// Sends every link that still runs this signal.
fn to_links(near: &Any, signal: Signal) -> Tested {
    let links = std::fs::read_to_string(near.home().join("links"))?;
    let links: Result<Vec<u32>, _> = links.lines().map(str::parse).collect();
    let mut reached = 0;
    for link in links? {
        // One that ended may have left its number to someone else.
        let args = Command::new("ps")
            .args(["-o", "args=", "-p", &link.to_string()])
            .output()?;
        if runs(link) && String::from_utf8(args.stdout)?.contains("phux") {
            let link = Pid::from_raw(link.try_into()?).ok_or("no process")?;
            kill_process(link, signal)?;
            reached += 1;
        }
    }
    assert!(reached > 0, "there is no link: {}", near.ran_there());
    Ok(())
}

/// It is the same shell. Only what differs from the last screen is painted, so no digit may be where
/// it was before.
#[test]
#[ignore = "needs the terminal client; a judge of `just blood-tui-check`"]
fn a_link_that_breaks_is_made_again() -> Tested {
    let (near, _far) = over_ssh()?;
    let mut person = near.at_a_terminal("attach", &["box/work"]);
    person.send(b"kept=$((30+7)); clear; echo $((kept*3003))\r");
    person.await_painted(&["111111"], SOON);
    // Were it cut at once, the client could know before it is typed into, and keep the keys for the
    // next link.
    to_links(&near, Signal::STOP)?;
    person.send(b"exit\r");
    person.await_painted(&["no answer from box"], SOON);
    // Lost with the link, which is said once there is another.
    to_links(&near, Signal::KILL)?;
    person.await_painted(&["Keys typed as the link dropped"], SOON);
    // The end of a command is not to run without its start, so typing goes on
    // after a pause (`PAUSE_NS` in blood/client/input/input.blood).
    std::thread::sleep(Duration::from_secs(1));
    person.send(b"clear; echo $((kept*6006))\r");
    person.await_painted(&["222222"], SOON);
    adds_up(&mut person, "50+5", "55");
    Ok(())
}

#[test]
fn a_computer_with_another_key_is_not_shown() -> Tested {
    let (near, _far) = over_ssh()?;
    std::fs::write(near.home().join("refusal"), CHANGED)?;
    let mut person = near.at_a_terminal("attach", &["box/work"]);
    person.await_painted(&["IDENTIFICATION HAS CHANGED"], SOON);
    assert!(!person.wait_exit(SOON).success());
    assert!(person.terminal_is_cooked() && !was_written(&person, ENTERS));
    Ok(())
}

/// By its address, over QUIC. `terminal_e2e::quic_restore_e2e` does so with a 1.x
/// server, which is greeted another way.
#[test]
#[ignore = "needs the terminal client; a judge of `just blood-tui-check`"]
fn a_server_is_shown_by_its_address() -> Tested {
    let mut paired = Paired::at(Computer::socket, |_| {
        Ok("inventory,observe,create,bind,input,signal@global".to_owned())
    })?;
    let token = std::fs::read_to_string(paired.here.home.path().join("token"))?;
    let of = |key: &str| {
        let mut lines = paired.trust.lines();
        let value = lines.find_map(|line| line.strip_prefix(key)?.strip_prefix(" = "));
        value
            .map(|value| value.trim_matches('"'))
            .ok_or("no such line")
    };
    let (cert, key) = (of("client-cert")?, of("client-key")?);
    let env = [("PHUX_WORKLOAD_CERT", cert), ("PHUX_WORKLOAD_KEY", key)];
    let quic = paired.quic.to_string();
    let args = [
        "--quic",
        &quic,
        "--token",
        token.trim(),
        "--cert-fingerprint",
        &paired.pin,
        "work",
    ];
    let mut person = paired.here.at_a_terminal_with(&env, "attach", &args);
    adds_up(&mut person, "40+2", "42");
    assert!(paired.here.phux(&["snapshot", "@1"])?.out.contains("42"));
    paired.here.stops()?;
    paired.server.wait()?;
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
    for (name, key, value, why) in [
        (
            "badtoken",
            "token-file",
            token.to_str().ok_or("no text")?,
            "pairing token refused",
        ),
        ("badserver", "cert-fingerprint", &wrong, "certificate"),
    ] {
        let lines = paired.trust.lines().map(|line| {
            if line.starts_with(key) {
                format!("{key} = \"{value}\"\n")
            } else {
                format!("{line}\n")
            }
        });
        dials(&config, name, &endpoint, &lines.collect::<String>())?;
        let mut person = here.at_a_terminal("attach", &[&format!("{name}/work")]);
        person.await_painted(&[why], SOON);
        assert!(!person.wait_exit(SOON).success(), "{name}");
        assert!(!was_written(&person, ENTERS), "{name}");
    }

    paired.here.stops()?;
    paired.server.wait()?;
    Ok(())
}
