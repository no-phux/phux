//! Another computer, reached over ssh, where no server runs. On 1.x every
//! command starts one there.

use super::{Fixture, assert_success, bounded_output};
use crate::common;

/// Who comes over ssh finds a server, and no shell started for it.
#[test]
fn a_connection_from_elsewhere_starts_the_server_and_no_session() {
    let mut fixture = Fixture::new();
    fixture.config("[[remote]]\nname = 'box'\nendpoint = 'ssh://box'\n");
    let ssh = fixture.dir.path().join("ssh");
    let phux = std::path::Path::new(crate::runner::phux_bin());
    let bin = phux.parent().expect("a folder").display();
    let script = format!("#!/bin/sh\nfor c; do :; done\nPATH='{bin}:/bin' exec sh -c \"$c\"\n");
    common::write_executable(&ssh, script);
    let mut look = fixture.command();
    look.env("PHUX_SSH", &ssh).args(["snapshot", "box/@1"]);
    let looked = bounded_output(&mut look);
    fixture.server.capture_pid();
    let said = String::from_utf8_lossy(&looked.stderr);
    assert!(said.contains("no such target"), "{said}");
    assert_eq!(fixture.status()["sessions"], serde_json::json!([]));
    fixture.assert_cleaned_up();
}

/// Two computers. On `box`, which this one reaches over ssh, no server runs.
fn here_and_there() -> (Fixture, Fixture) {
    let (mut here, there) = (Fixture::new(), Fixture::new());
    here.config("[[remote]]\nname = 'box'\nendpoint = 'ssh://box'\n");
    assert_success(&here.ensure());
    let phux = std::path::Path::new(crate::runner::phux_bin());
    let bin = phux.parent().expect("a folder").display();
    let env: String = there
        .command()
        .get_envs()
        .filter_map(|(key, value)| Some((key.to_str()?, value?.to_str()?)))
        .filter(|(key, _)| *key != "PATH")
        .map(|(key, value)| format!(" {key}='{value}'"))
        .collect();
    let script = format!(
        "#!/bin/sh\nfor c; do :; done\nexec env -i{env} PATH='{bin}:/usr/bin:/bin' sh -c \"$c\"\n"
    );
    common::write_executable(here.dir.path().join("ssh"), script);
    (here, there)
}

fn does_there(here: &Fixture, there: &mut Fixture, args: &[&str]) -> serde_json::Value {
    let ssh = here.dir.path().join("ssh");
    let done = bounded_output(here.command().env("PHUX_SSH", ssh).args(args));
    assert!(done.status.success(), "{done:?}");
    there.server.capture_pid();
    serde_json::from_slice(&done.stdout).expect("a document")
}

#[test]
fn a_file_is_copied_from_a_computer_where_no_server_runs() {
    let (here, mut there) = here_and_there();
    let file = there.dir.path().join("a.txt");
    std::fs::write(&file, "one").expect("write");
    let host = bounded_output(here.command().args(["whoami", "--json"]));
    let host: serde_json::Value = serde_json::from_slice(&host.stdout).expect("a document");
    let to = format!("{}:", host["host"].as_str().expect("a host"));
    let from = format!("box:{}", file.display());
    let copied = does_there(&here, &mut there, &["cp", "--json", &from, &to]);
    assert_eq!(copied["bytes"], 3, "{copied}");
}

#[test]
fn a_pane_is_opened_on_a_computer_where_no_server_runs() {
    let (here, mut there) = here_and_there();
    let spawn = ["spawn", "--json", "--remote", "box", "--", "/bin/cat"];
    does_there(&here, &mut there, &spawn);
    let status = there.status();
    assert_ne!(status["sessions"], serde_json::json!([]), "{status}");
}
