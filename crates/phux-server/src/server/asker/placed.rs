//! Whether anything says where a process was started.
//!
//! What started it may be gone. Then the session that it runs in can still say
//! so, and the variables that it has. Where it can't be seen who started a
//! program, it is not taken for the person.

use nix::unistd::{Pid, getsid};
use phux_resource::proc_query::{env_is_untold, process_parent, process_start_time};

use super::GENERATIONS;

/// A process, as far as the system says it.
#[derive(Debug, Clone, Copy)]
struct Seen {
    pid: i32,
    session: i32,
    /// None for the program of another user on a Mac.
    started: Option<u64>,
}

fn seen(pid: i32) -> Option<Seen> {
    let session = getsid(Some(Pid::from_raw(pid))).ok()?.as_raw();
    Some(Seen {
        pid,
        session,
        started: process_start_time(pid),
    })
}

/// Whether the session of `first`, which init took over or started, says where
/// it comes from. `leader` is what has the number of the session now.
///
/// The system itself started what is in its own session, such as Terminal, and
/// what leads one is a server of its own, such as tmux.
fn says_its_session(first: Seen, leader: Option<Seen>) -> bool {
    let is_of_the_system = first.session == 1 || first.session == first.pid;
    is_of_the_system
        || leader.is_some_and(|leader| {
            // Another has its number by now.
            let is_later = first.started.is_some() && leader.started > first.started;
            leader.session == first.session && !is_later
        })
}

/// Whether something says where this process was started: what is above it, its
/// session or a variable. `untold` is whether the system tells no variables of
/// a process.
fn is_placed_by(pid: i32, untold: impl Fn(i32) -> bool) -> bool {
    let above: Vec<i32> =
        std::iter::successors(Some(pid), |pid| process_parent(*pid).filter(|up| *up > 1))
            .take(GENERATIONS)
            .collect();
    if above.contains(&std::process::id().cast_signed()) || !above.iter().all(|pid| untold(*pid)) {
        return true;
    }
    let first = above.last().and_then(|pid| seen(*pid));
    first.is_some_and(|first| says_its_session(first, seen(first.session)))
}

/// Whether something says where this process was started.
pub(super) fn is_placed(pid: i32) -> bool {
    is_placed_by(pid, env_is_untold)
}

#[cfg(test)]
mod tests {
    use super::{Seen, is_placed_by, says_its_session};
    use phux_resource::proc_query::process_parent;
    use std::process::Command;

    const fn of(pid: i32, session: i32, started: Option<u64>) -> Seen {
        Seen {
            pid,
            session,
            started,
        }
    }

    #[test]
    fn a_program_has_a_place_while_its_session_says_so() {
        let system = Some(of(1, 1, None));
        for (what, first, leader, is_placed) in [
            ("Terminal", of(50, 1, Some(5)), system, true),
            (
                "the terminal of an editor",
                of(51, 1, Some(5)),
                system,
                true,
            ),
            ("tmux", of(52, 52, Some(5)), Some(of(52, 52, Some(5))), true),
            ("ssh", of(53, 53, None), Some(of(53, 53, None)), true),
            (
                "a job in the background of a shell in Terminal",
                of(54, 70, Some(5)),
                Some(of(70, 70, None)),
                true,
            ),
            (
                "one whose terminal is gone",
                of(55, 70, Some(5)),
                None,
                false,
            ),
            (
                "and a later process has its number",
                of(56, 70, Some(5)),
                Some(of(70, 1, Some(9))),
                false,
            ),
            (
                "or begins a session with it",
                of(57, 70, Some(5)),
                Some(of(70, 70, Some(9))),
                false,
            ),
        ] {
            assert_eq!(says_its_session(first, leader), is_placed, "{what}");
        }
    }

    #[test]
    fn a_program_of_which_nothing_says_where_it_was_started_has_no_place()
    -> Result<(), Box<dyn std::error::Error>> {
        // The shell leads a session of its own and ends, and `sleep` goes on.
        let script = "use POSIX; if ($p = fork) { waitpid $p, 0; exit } POSIX::setsid(); \
                      exec '/bin/sh', '-c', 'sleep 5 </dev/null >/dev/null 2>&1 & echo $!'";
        let said = Command::new("perl").args(["-e", script]).output()?;
        let pid: i32 = String::from_utf8(said.stdout)?.trim().parse()?;
        // Elsewhere another process can take the place of its parents.
        let is_alone = process_parent(pid) == Some(1);
        assert!(is_alone || !cfg!(target_os = "macos"));
        assert_eq!(is_placed_by(pid, |_| true), !is_alone);
        assert!(is_placed_by(pid, |_| false));
        assert!(is_placed_by(std::process::id().cast_signed(), |_| true));
        Ok(())
    }
}
