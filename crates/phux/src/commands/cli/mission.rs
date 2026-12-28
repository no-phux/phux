//! `phux mission`: what its command line takes.

use std::path::PathBuf;

use usage::{Args, Subcommands};

/// See who does what for one goal, and what is done
///
/// A mission is a session with a goal and a list of tasks. What each agent
/// does is read from its block at that moment, so nobody keeps it up to
/// date. Without a subcommand it shows the mission of this session, or all
/// there are. The tasks go when the session is killed, and `phux kill`
/// names them first.
///
/// Exit status: 0 success; 1 refused, or a check that failed; 2 the command
/// line was refused.
#[derive(Debug, Args)]
#[usage(
    args_conflicts_with_subcommands = true,
    example = "phux mission new \"Ship the login page\"",
    example = "phux mission add \"fix the redirect\" -m \"It loses the query.\"",
    example = "phux mission start 1 claude-code",
    example = "phux mission done -- just test"
)]
pub(crate) struct MissionArgs {
    #[usage(subcommand)]
    pub(crate) action: Option<MissionAction>,

    /// Its session. Default: this one, or the only one
    #[usage(short = 's', long, global, value_name = "SESSION", complete = crate::commands::completers::targets)]
    pub(crate) session: Option<String>,

    /// Keep showing it as it changes, until Ctrl-C. With `--json`, one
    /// document a line.
    #[usage(short = 'w', long)]
    pub(crate) watch: bool,

    /// Print JSON instead of text (`phux help json`).
    #[usage(long, global)]
    pub(crate) json: bool,
}

#[derive(Debug, Subcommands)]
pub(crate) enum MissionAction {
    /// Give a session a goal
    ///
    /// Without `-s` it is the session that this is typed in, else the only one,
    /// if no other mission runs there.
    /// Said again it changes the goal and keeps the tasks. The session stays
    /// from then on when its last block closes.
    New {
        /// What all of it is for.
        #[usage(value_name = "GOAL")]
        goal: String,
    },
    /// Add a task and print its number
    Add {
        /// One line that names it.
        #[usage(value_name = "TITLE")]
        title: String,
        /// The brief: all that whoever does it has to know. `-` reads it
        /// from stdin.
        #[usage(short = 'm', long, value_name = "TEXT")]
        brief: Option<String>,
    },
    /// Show a task: its brief, what was said, and its proof
    Show {
        /// The task's number. Default: the one that this block does.
        #[usage(value_name = "N")]
        task: Option<u32>,
        /// Only the title and the brief, and only if they are still these.
        #[usage(long, hide, value_name = "PRINT")]
        seen: Option<String>,
    },
    /// Start an agent in a new tab and give it a task
    ///
    /// The agent is told to read the task with `phux mission show`; the
    /// brief is never on a command line.
    Start {
        /// The task's number.
        #[usage(value_name = "N")]
        task: u32,
        /// Integration to launch (from `phux launch --list`). Default: the
        /// only one there is.
        #[usage(value_name = "INTEGRATION")]
        integration: Option<String>,
        /// The folder it works in. Default: the current one.
        #[usage(short = 'c', long, value_name = "DIR")]
        cwd: Option<PathBuf>,
        /// More arguments for the agent, after `--`. What it is told comes
        /// after them.
        #[usage(double_dash = "required")]
        extra: Vec<String>,
        /// Only if its title and its brief are still these.
        #[usage(long, hide, value_name = "PRINT")]
        seen: Option<String>,
    },
    /// Let the board start the next open task by itself
    ///
    /// It starts the lowest open task, as `start` does, while fewer than HOW
    /// blocks do tasks. It starts the tasks that are open now, and those that you
    /// add: read what others wrote (`show N`) before you turn it on. One that
    /// somebody else adds or changes waits, and the board says so. An agent that
    /// starts so gets the title and the brief as they were then, or nothing.
    ///
    /// It stops at the first agent that ends, does not start, or is idle for two
    /// minutes with its task open, and says why. Others go on. An upgrade of the
    /// server keeps it on, and a restart does not. Only you turn it on, or a
    /// program in a block of yours. It opens a board if there is none; closing
    /// that ends it.
    Auto {
        /// Agents at once, or `off`, which ends no agent.
        #[usage(value_name = "HOW")]
        most: String,
        /// Integration that it launches. Default: that of the open board, else
        /// the only one there is.
        #[usage(long, value_name = "INTEGRATION")]
        with: Option<String>,
    },
    /// Open the board as a block that every client shows
    ///
    /// It stands beside this one when this is typed in the mission's session,
    /// else in a new tab there. It shows the mission of the session that it is
    /// in. A person takes a task there, starts an agent on it, and says that it
    /// is done.
    Board {
        /// Integration that its Start button launches (from `phux launch
        /// --list`). Default: the only one there is.
        #[usage(long, value_name = "INTEGRATION")]
        with: Option<String>,
    },
    /// Say that a block does a task
    Take {
        /// The task's number.
        #[usage(value_name = "N")]
        task: u32,
        /// That block. Default: the one this is typed in.
        #[usage(long, value_name = "TARGET", complete = crate::commands::completers::targets)]
        block: Option<String>,
    },
    /// Say in one line how a task goes
    Say {
        /// What works now, and what is next.
        #[usage(value_name = "TEXT")]
        text: String,
        #[usage(flatten)]
        task: TaskOpt,
    },
    /// Say that a task is done, and prove it
    ///
    /// Runs the command after `--` here. The task is done only if it ends
    /// with 0, and keeps the command, how long it took and the commit it ran
    /// on, and the block it was typed in. phux waits as long as it takes.
    /// Without a command it is done and not checked.
    Done {
        #[usage(flatten)]
        task: TaskOpt,
        /// One line about it.
        #[usage(short = 'm', long, value_name = "TEXT")]
        note: Option<String>,
        /// The check to run, after `--`.
        #[usage(trailing_var_arg)]
        check: Vec<String>,
    },
    /// Take a task off the list without doing it
    Drop {
        /// The task's number.
        #[usage(value_name = "N")]
        task: u32,
    },
    /// Bring the tasks that phux 1.x kept on this computer
    ///
    /// Each comes once, however often this is said. What phux 1.x kept stays
    /// where it is, unchanged.
    Import {
        /// Only those of this repository, as phux 1.x named it:
        /// `github.com/acme/web`.
        #[usage(value_name = "REPO")]
        repo: Option<String>,
    },
    /// Open a task again that was done or dropped
    Reopen {
        /// The task's number.
        #[usage(value_name = "N")]
        task: u32,
    },
}

#[derive(Debug, Args)]
pub(crate) struct TaskOpt {
    /// The task's number. Default: the one that this block does.
    #[usage(short = 't', long, value_name = "N")]
    pub(crate) task: Option<u32>,
}
