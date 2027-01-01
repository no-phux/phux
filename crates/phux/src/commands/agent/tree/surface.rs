//! `phux agent surface open|publish|snapshot|follow|mirror`: the verbs over
//! a `PixelSurface`, whose documents are PNG or JPEG images and go to
//! files.

use std::path::PathBuf;

use crate::commands::Refused;

/// `phux agent surface open|publish|snapshot|follow`: the same verbs over a
/// `PixelSurface`, whose documents are PNG or JPEG images and go to files.
#[derive(Debug, usage::Subcommands)]
pub(crate) enum SurfaceAction {
    /// Open a surface for a program of yours
    #[usage(hide)]
    Open(Refused),
    /// Replace a surface
    #[usage(hide)]
    Publish(Refused),
    /// Write the surface's newest image to a file
    Snapshot {
        /// The surface.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// Where the image goes; stdout when absent, unless stdout is a
        /// terminal.
        #[usage(long, value_name = "PATH")]
        out: Option<PathBuf>,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// The picture of a window or a display
    #[usage(hide)]
    Mirror(Refused),
    /// The configured mirrors
    #[usage(hide)]
    Standing(Refused),
    /// What a mirror could show
    #[usage(hide)]
    Targets(Refused),
    /// Each picture as it arrives
    #[usage(hide)]
    Follow(Refused),
}
