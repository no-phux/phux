//! `phux web`.

use usage::Args;

/// Show phux in a browser on this computer.
#[derive(Debug, Args)]
#[usage(
    about = "Show phux in a browser on this computer",
    long_about = "Show phux in a browser on this computer\n\n\
            Prints an address and opens it, until Ctrl-C. Only this computer \
            can reach it, and only with the secret in the address, which is \
            new each time. One page is open at a time: another one takes its \
            place. The page may do what this command may do.\n\n\
            Run in a pane, it opens nothing: click the address.",
    example = "phux web",
    example = "phux web work --port 8080"
)]
pub(crate) struct WebArgs {
    /// The session to show.
    #[usage(complete = crate::commands::completers::sessions)]
    pub(crate) session: Option<String>,

    /// The port, in place of any free one.
    #[usage(long, value_name = "PORT")]
    pub(crate) port: Option<u16>,

    /// Print the address and open nothing.
    #[usage(long)]
    pub(crate) no_open: bool,
}
