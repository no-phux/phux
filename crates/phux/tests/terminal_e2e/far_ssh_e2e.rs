//! An attach over ssh's own pipes, and a host whose key changes under it.

use crate::common;
use crate::far_host_e2e::{DEADLINE, SIZE, ends_saying, left_in, tmp};

use std::path::{Path, PathBuf};

const SESSION: &str = "work";
const CHANGED: &str = "@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @\n\
    Host key verification failed.\n";

/// An ssh that runs the far end of the link here. It writes down what it was
/// asked for and which processes the links are, and refuses with what is in
/// `refusal` once there is such a file.
struct Ssh {
    dir: tempfile::TempDir,
}

impl Ssh {
    fn to(socket: &Path) -> Self {
        let dir = tempfile::tempdir().expect("ssh directory");
        let script = format!(
            "#!/bin/sh\n\
             cd '{dir}'\n\
             echo \"$*\" >>asked\n\
             for last in \"$@\"; do\n\
               case \"$last\" in\n\
                 -G) echo 'hostname 127.0.0.1'; exit 0 ;;\n\
                 check) exit 1 ;;\n\
               esac\n\
             done\n\
             if [ -e refusal ]; then cat refusal >&2; exit 255; fi\n\
             case \"$*\" in *' -N '*) exit 0 ;; esac\n\
             case \"$last\" in\n\
               *stdio-bridge*) echo $$ >>links; exec '{phux}' stdio-bridge --socket '{socket}' ;;\n\
             esac\n\
             exit 1\n",
            dir = dir.path().display(),
            phux = crate::runner::phux_bin(),
            socket = socket.display(),
        );
        common::write_executable(&dir.path().join("ssh"), script);
        Self { dir }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn asked(&self) -> String {
        std::fs::read_to_string(self.file("asked")).expect("what ssh was asked")
    }

    /// End every link: the built-in client may have made more than the one it
    /// attached by.
    fn break_links(&self) {
        let links = std::fs::read_to_string(self.file("links")).expect("the links' processes");
        let mut broken = 0;
        for link in links.lines() {
            // One that ended may have left its number to someone else.
            let is_link = std::process::Command::new("ps")
                .args(["-o", "args=", "-p", link])
                .output()
                .is_ok_and(|ps| String::from_utf8_lossy(&ps.stdout).contains("stdio-bridge"));
            if is_link {
                common::signal(link.parse().expect("process id"), libc::SIGKILL)
                    .expect("break a link");
                broken += 1;
            }
        }
        assert!(broken > 0, "no link to break in {links}");
    }
}

#[test]
#[ignore = "spawns a real server and an attached PTY client; run in the e2e lane"]
fn a_changed_host_key_ends_the_reconnect_at_once() {
    let server = common::ServerGuard::builder("far-ssh")
        .seed_command("exec /bin/sh")
        .isolated_home()
        .start_with(|_| {});
    let (ssh, tmp) = (Ssh::to(&server.socket), tmp());
    let mut client =
        common::PtyAttach::start_dialing(&["--ssh", "far", SESSION], SIZE, |_, command| {
            for (key, value) in server.isolated_home().env() {
                if key != "XDG_CONFIG_HOME" {
                    command.env(key, value);
                }
            }
            command.env("PHUX_SSH", ssh.file("ssh"));
            command.env("TMPDIR", tmp.path());
        });
    client.await_painted(&["$"], DEADLINE);
    std::fs::write(ssh.file("refusal"), CHANGED).expect("change the key");
    let before = ssh.asked().len();
    ssh.break_links();
    ends_saying(&mut client, "different host key");
    // Asked no more than it takes to be refused, and nothing weaker tried.
    let asked = ssh.asked();
    let after = &asked[before..];
    assert!(!after.contains(" -t "), "{after}");
    assert!(!after.contains("StrictHostKeyChecking"), "{after}");
    assert!(after.lines().count() <= 6, "{after}");
    assert_eq!(left_in(tmp.path()), 0);
}
