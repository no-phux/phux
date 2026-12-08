//! `phux clipboard`.

use usage::{Args, Subcommands};

/// Copy to or paste from the clipboard of the person typing in this pane.
#[derive(Debug, Args)]
#[usage(
    about = "Copy to or paste from your own clipboard",
    long_about = "Copy to or paste from your own clipboard\n\n\
            Reaches the clipboard of the person typing in this pane, on their \
            machine, through the attached client that last typed here. Run inside \
            a phux pane. That client treats a copy as the pane's OSC 52 write and a \
            paste as its OSC 52 read: `defaults.clipboard-write` and \
            `defaults.clipboard-read` apply, with the same prompt. A paste exits 1 \
            when no attached client can answer, the read is denied or declined, or \
            nobody answers for 60 seconds.",
    example = "echo hi | phux clipboard copy",
    example = "phux clipboard paste > notes.txt"
)]
pub(crate) struct ClipboardArgs {
    #[usage(subcommand)]
    pub(crate) action: ClipboardAction,
}

#[derive(Debug, Subcommands)]
pub(crate) enum ClipboardAction {
    /// Put standard input (UTF-8, at most 1 MiB) on the clipboard
    Copy,
    /// Print the clipboard
    Paste,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::Command;

    #[test]
    fn copy_and_paste_parse_and_nothing_else_does() {
        for (word, copy) in [("copy", true), ("paste", false)] {
            let cli = crate::parse_cli(["phux", "clipboard", word]).expect(word);
            let Some(Command::Clipboard(ClipboardArgs { action })) = cli.command else {
                panic!("{word}: not a clipboard verb");
            };
            assert_eq!(matches!(action, ClipboardAction::Copy), copy, "{word}");
        }
        for argv in [&["phux", "clipboard"][..], &["phux", "clipboard", "cut"]] {
            assert!(crate::parse_cli(argv.iter().copied()).is_err(), "{argv:?}");
        }
    }
}
