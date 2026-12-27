//! `phux agent doc open|publish|snapshot|follow`: the verbs over a typed
//! `Document`, whose documents are of the content type it was opened with.
//! `serve` is the producer contract any language speaks over a pipe;
//! `folder` and `notifications` are producers built on it
//! (`docs/resource-kinds.md#publish-your-own-kind`).

use std::path::PathBuf;

/// `phux agent doc open|publish|snapshot|follow`.
#[derive(Debug, usage::Subcommands)]
pub(crate) enum DocAction {
    /// Open a document under the pane its producer runs in
    Open {
        /// The parent pane.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// The content type, a MIME type such as `text/markdown`.
        #[usage(long = "type", value_name = "MIME")]
        content_type: String,
        /// A name for the document.
        #[usage(long, value_name = "NAME")]
        name: Option<String>,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Replace the document from a file, or stdin
    Publish {
        /// The document resource.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// The document; stdin when absent.
        #[usage(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Write the newest document to a file, or stdout
    ///
    /// Text goes out with control characters shown as signs; a binary
    /// document goes only into a pipe.
    Snapshot {
        /// The document resource.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// Where the document goes; stdout when absent.
        #[usage(long, value_name = "PATH")]
        out: Option<PathBuf>,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Produce a document over a pipe until stdin ends
    ///
    /// Each stdin line `{"text": ...}` or `{"base64": ...}` replaces the
    /// document; stdout prints an `opened` line, then one `input` line per
    /// viewer intent.
    Serve {
        /// The content type, a MIME type such as `text/markdown`.
        #[usage(long = "type", value_name = "MIME")]
        content_type: String,
        /// A name for the document.
        #[usage(long, value_name = "NAME")]
        name: Option<String>,
        /// The parent pane; this process's own pane when absent.
        #[usage(long, value_name = "PANE")]
        pane: Option<String>,
    },
    /// Keep a directory listed as a Markdown document, refreshed on change
    ///
    /// A `navigate` intent opens a subdirectory.
    Folder {
        /// The directory.
        path: PathBuf,
        /// A name for the document; the directory's name when absent.
        #[usage(long, value_name = "NAME")]
        name: Option<String>,
        /// The parent pane; this process's own pane when absent.
        #[usage(long, value_name = "PANE")]
        pane: Option<String>,
        /// How long between rereads (default 2s). A bare number is seconds.
        #[usage(long, value_name = "DURATION")]
        interval: Option<crate::commands::duration::DurationArg>,
    },
    /// Keep this host's desktop notifications as a Markdown document
    ///
    /// Linux only: reads freedesktop Notifications on the session bus.
    Notifications {
        /// A name for the document (default `notifications`).
        #[usage(long, value_name = "NAME")]
        name: Option<String>,
        /// The parent pane; this process's own pane when absent.
        #[usage(long, value_name = "PANE")]
        pane: Option<String>,
        /// How many to keep, newest first (default 50).
        #[usage(long, value_name = "N")]
        keep: Option<usize>,
    },
    /// Write every document as it arrives
    Follow {
        /// The document resource.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// Where each document goes, replacing the file; stdout when absent.
        #[usage(long, value_name = "PATH")]
        out: Option<PathBuf>,
        /// Give up after this long. A bare number is seconds.
        #[usage(long, value_name = "DURATION")]
        timeout: Option<crate::commands::duration::DurationArg>,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
}
