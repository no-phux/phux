//! When what was written into a unit takes hold, in words.

use std::path::Path;

use super::{Manager, launchd_target, run_tool, uid};

/// Who updated has nothing to do, so it names no command: on a Mac the only
/// one that would hurry it ends every pane.
const AFTER_UPDATE: &str = "Your phux service is set up for this phux. That takes hold by itself, at the latest\n\
     when you log in again. Nothing was stopped, and there is nothing to do.";

/// Say, per platform, whether the policy just written is in effect, and what
/// making it so would cost, to somebody who asked for it.
pub(super) fn report_policy_reach(manager: Manager, unit_path: &Path, live: bool) {
    let was_read = warned(reread(manager, run_tool));
    match manager {
        Manager::Systemd => outln!("{}", systemd_words(was_read)),
        Manager::Launchd => outln!("{}", launchd_words(unit_path, live)),
    }
}

/// The same after `phux update`; without `print` the unit is still read again.
pub(super) fn report_after_update(manager: Manager, print: bool) {
    let read = reread(manager, run_tool);
    if print {
        outln!("\n{}", after_update_words(warned(read)));
    }
}

fn warned(read: Result<(), String>) -> bool {
    read.inspect_err(|err| warn!("service: {err}")).is_ok()
}

/// Have the init system read its units again. launchd can't without ending the
/// job, and does it at the next login.
fn reread(
    manager: Manager,
    run_tool: impl FnOnce(&str, &[String]) -> Result<(), String>,
) -> Result<(), String> {
    match manager {
        Manager::Systemd => {
            let args = ["--user".to_owned(), "daemon-reload".to_owned()];
            run_tool("systemctl", &args)
        }
        Manager::Launchd => Ok(()),
    }
}

const fn after_update_words(was_read: bool) -> &'static str {
    if was_read {
        AFTER_UPDATE
    } else {
        systemd_words(false)
    }
}

const fn systemd_words(was_read: bool) -> &'static str {
    if was_read {
        "systemd re-read the unit. The running server kept running, and the corrected\n\
         policy governs its next exit."
    } else {
        "The file is correct, but systemd is still holding the definition it loaded\n\
         earlier. Run `systemctl --user daemon-reload` to pick this up; it stops\n\
         nothing."
    }
}

fn launchd_words(unit_path: &Path, live: bool) -> String {
    let cost = if live {
        "To make it active right now, at the cost of every running pane and its\n\
         in-flight shells and agents (`phux ls` shows what would be lost):"
    } else {
        "Nothing is listening on this unit's socket, so there are no panes to lose.\n\
         To make it active right now:"
    };
    format!(
        "The corrected policy is NOT active yet. launchd has no way to re-read a plist\n\
         for a job that is already loaded — `bootout` is the only path, and it stops the\n\
         job. So the loaded job keeps the old policy for now.\n\n\
         It fixes itself at your next login or reboot, when launchd bootstraps the job\n\
         from the file above. No action needed.\n\n\
         {cost}\n\n    launchctl bootout {}\n    launchctl bootstrap gui/{} {}",
        launchd_target(),
        uid(),
        unit_path.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn systemd_reads_its_units_again_and_launchd_is_left_alone() {
        let called = std::cell::Cell::new(0);
        let tool = |program: &str, args: &[String]| {
            called.set(called.get() + 1);
            assert_eq!(program, "systemctl");
            assert_eq!(args, ["--user", "daemon-reload"]);
            Ok(())
        };
        assert_eq!(reread(Manager::Launchd, tool), Ok(()));
        assert_eq!(called.get(), 0);
        assert_eq!(reread(Manager::Systemd, tool), Ok(()));
        assert_eq!(called.get(), 1);
    }

    /// Whoever reads a command right after an update runs it.
    #[test]
    fn an_update_names_nothing_to_run() {
        let words = after_update_words(reread(Manager::Systemd, |_, _| Ok(())).is_ok());
        assert!(words.contains("nothing to do"), "{words}");
        for tool in ["launchctl", "systemctl", "`"] {
            assert!(!words.contains(tool), "{words}");
        }
    }

    #[test]
    fn an_update_that_systemd_did_not_read_says_what_is_left_to_do() {
        let read = reread(Manager::Systemd, |_, _| Err("no bus".to_owned()));
        let words = after_update_words(read.is_ok());
        assert!(!words.contains("nothing to do"), "{words}");
        assert!(words.contains("systemctl --user daemon-reload"), "{words}");
    }

    #[test]
    fn who_asks_reads_what_it_costs_before_the_commands() {
        let unit = Path::new("/agents/phux.plist");
        for (live, cost) in [(true, "every running pane"), (false, "no panes to lose")] {
            let words = launchd_words(unit, live);
            let (before, commands) = words.split_once("    launchctl").unwrap_or_default();
            assert!(before.contains("No action needed"), "{words}");
            assert!(before.contains(cost), "{words}");
            assert!(commands.contains("bootstrap gui/"), "{words}");
            assert!(commands.ends_with("/agents/phux.plist"), "{words}");
        }
    }
}
