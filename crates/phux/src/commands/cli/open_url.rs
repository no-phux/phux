//! `phux open-url`.

use usage::Args;

/// Ask to open a link on your own machine.
#[derive(Debug, Args)]
#[usage(
    about = "Ask to open a link on your own machine",
    long_about = "Ask to open a link on your own machine\n\n\
            The link opens on the machine of the person typing in this pane. \
            Run inside a phux pane. The attached client that last typed here asks \
            its user, showing the whole link; only http and https links are asked \
            about. Exits 0 once the link is opened, 1 when it was not: declined, \
            unanswered for 60 seconds, or no attached client can ask.\n\n\
            On a server with no screen, panes' programs use it as their \
            browser (`[defaults] browser-shim`).",
    example = "phux open-url https://phux.sh",
    example = "phux open-url http://localhost:3000"
)]
pub(crate) struct OpenUrlArgs {
    /// The link.
    pub(crate) url: String,

    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,
}
