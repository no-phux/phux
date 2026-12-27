//! When what was written into a unit takes hold, in words.

use std::path::Path;

use super::{Manager, launchd_target, run_tool, uid};

/// After `phux update`. Who updated has nothing to do, so it names no command:
/// on a Mac the only one that would hurry it ends every pane.
pub(super) const AFTER_UPDATE: &str = "Your phux service runs this phux from its next start on, at the latest when you log\n\
     in again. Nothing was stopped, and there is nothing to do.";

/// Say, per platform, whether the policy just written is in effect, and what
/// making it so would cost, to somebody who asked for it.
pub(super) fn report_policy_reach(manager: Manager, unit_path: &Path, live: bool, print: bool) {
    report_policy_reach_with(manager, unit_path, live, print, run_tool);
}

fn report_policy_reach_with(
    manager: Manager,
    unit_path: &Path,
    live: bool,
    print: bool,
    run_tool: impl FnOnce(&str, &[String]) -> Result<(), String>,
) {
    let words = match manager {
        Manager::Systemd => {
            let reload = ["--user".to_owned(), "daemon-reload".to_owned()];
            let reload = run_tool("systemctl", &reload);
            if let Err(err) = &reload
                && print
            {
                warn!("service: {err}");
            }
            systemd_words(reload.is_ok()).to_owned()
        }
        Manager::Launchd => launchd_words(unit_path, live),
    };
    if print {
        outln!("{words}");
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
    fn silent_systemd_policy_reconciliation_still_reloads_the_unit() {
        let called = std::cell::Cell::new(false);
        report_policy_reach_with(
            Manager::Systemd,
            Path::new("unused"),
            false,
            false,
            |program, args| {
                called.set(true);
                assert_eq!(program, "systemctl");
                assert_eq!(args, ["--user", "daemon-reload"]);
                Ok(())
            },
        );
        assert!(
            called.get(),
            "JSON mode must suppress output, not side effects"
        );
    }

    /// Whoever reads a command right after an update runs it.
    #[test]
    fn an_update_names_nothing_to_run() {
        assert!(AFTER_UPDATE.contains("nothing to do"));
        assert!(AFTER_UPDATE.contains("log\nin again"));
        for tool in ["launchctl", "systemctl", "`"] {
            assert!(!AFTER_UPDATE.contains(tool), "{tool}");
        }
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
