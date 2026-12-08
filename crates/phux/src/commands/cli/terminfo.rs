//! `phux terminfo`.

use usage::Args;

/// Install xterm-phux, the terminfo entry for panes
///
/// xterm-phux tells programs what a pane can draw beyond xterm-256color:
/// styled and coloured underlines, synchronized output, cursor shapes and
/// true colour. With `defaults.term = "auto"` (the default) new panes use
/// it once `setup` has installed it, and xterm-256color until then.
#[derive(Debug, Args)]
#[usage(
    example = "phux terminfo setup",
    example = "phux terminfo status --json",
    example = "phux terminfo host mini"
)]
pub(crate) struct TerminfoArgs {
    #[usage(subcommand)]
    pub(crate) action: TerminfoAction,
}

/// `phux terminfo <action>`.
#[derive(Debug, usage::Subcommands)]
pub(crate) enum TerminfoAction {
    /// Install xterm-phux in ~/.terminfo and write the ssh guard
    ///
    /// Compiles the entry with `tic`, so new panes get TERM=xterm-phux.
    /// A host you ssh to without the entry cannot describe that TERM;
    /// source the guard it writes (`ssh-term.sh` beside your config) from
    /// your shell's startup file, and ssh from a pane sends
    /// xterm-256color instead. `phux terminfo host` installs the entry on
    /// a host.
    Setup {
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Report which TERM a new pane gets, and why
    Status {
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Print the xterm-phux terminfo source
    Show,
    /// Install xterm-phux on another machine over ssh
    ///
    /// DESTINATION is a registered machine's name (`phux host ls`) or
    /// anything ssh accepts. The source is piped to `tic` there, into
    /// that user's ~/.terminfo.
    Host {
        /// The machine's name or ssh destination.
        #[usage(value_name = "DESTINATION")]
        destination: String,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
}
