use std::io::Write as _;
use std::os::unix::net::UnixStream;
use std::process::Command;
use std::time::Duration;

use super::{Kept, Turns, programs};

/// More than the keeper has file numbers for.
const CALLERS: usize = 40;

/// Callers without number take all its file numbers. It neither spins nor keeps
/// the store from those who come after them.
#[test]
fn a_keeper_without_file_numbers_is_quiet_and_comes_back() {
    let turns = Turns::of(programs::both());
    let keeper = turns.command(1, "nobody");
    let program = keeper.get_program().to_owned();
    let mut limited = Command::new("/bin/sh");
    let limit = "ulimit -n 30; exec \"$0\" \"$@\"";
    limited.args(["-c", limit]).arg(program).env_clear();
    limited.envs(
        keeper
            .get_envs()
            .filter_map(|(key, value)| Some((key, value?))),
    );
    let keeper = Kept::starts(limited);
    while turns.caller().is_none() {
        assert!(
            keeper.outlives(Duration::from_millis(10)),
            "it never was there"
        );
    }
    let build = turns.build(1);
    let callers: Vec<_> = (0..CALLERS).map_while(|_| turns.calls(&build)).collect();
    assert!(callers.len() > 20, "only {} were let in", callers.len());
    let lives = keeper.outlives(Duration::from_secs(2));
    // The Rust program leaves then.
    assert!(lives || !programs::is_another(), "it left");
    if lives {
        #[cfg(target_os = "linux")]
        assert!(worked(keeper.child.id()) < 50, "it spins");
    }
    drop(callers);
    assert!(turns.takes_path(1, "/after") > 0);
}

impl Turns {
    /// A keeper of another build leaves. `phux --version` has the number second, and a release of a channel adds its
    /// commit to it, which the keeper does not count.
    fn build(&self, program: usize) -> String {
        let said = self.command(program, "nobody").arg("--version").output();
        let said = String::from_utf8(said.unwrap().stdout).unwrap();
        let version = said.split_whitespace().nth(1).unwrap();
        let version = version.split('+').next().unwrap();
        format!("{version}/keeper-9")
    }

    /// Somebody who says nothing to the end, and waits for a letter.
    fn calls(&self, build: &str) -> Option<UnixStream> {
        let mut caller = self.caller()?;
        let wait = r#"{"op":"wait_mail","reader":"ana","timeout_ms":60000,"limit":0}"#;
        let line = format!("{{\"build\":\"{build}\",\"request\":{wait}}}");
        writeln!(caller, "{line}").ok()?;
        Some(caller)
    }
}

/// The hundredths of a second that it has worked.
#[cfg(target_os = "linux")]
fn worked(pid: u32) -> u64 {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    let (_, after) = stat.rsplit_once(") ").unwrap();
    let fields: Vec<_> = after.split(' ').collect();
    fields[11..13]
        .iter()
        .map(|ticks| ticks.parse::<u64>().unwrap())
        .sum()
}
