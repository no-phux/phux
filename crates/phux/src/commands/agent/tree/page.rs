//! `phux agent page mirror|navigate|click|type|key|scroll|paste|copy`: a
//! browser page as a tree and a surface, and input for it.

use crate::commands::Refused;

/// `phux agent page mirror`: drive a browser page over the Chrome debugging protocol (CDP).
#[derive(Debug, usage::Subcommands)]
pub(crate) enum PageAction {
    /// A page of a browser that runs already
    #[usage(hide)]
    Mirror(Refused),
    /// Load a URL in a mirrored page
    Navigate {
        /// The page's surface or tree.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// The URL to load.
        url: String,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Click a mirrored page at a point of its surface image, in image pixels
    Click {
        /// The page's surface or tree.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// Pixels from the image's left edge.
        #[usage(value_name = "X")]
        x: u32,
        /// Pixels from the image's top edge.
        #[usage(value_name = "Y")]
        y: u32,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Drag across a mirrored page or screen with the left button
    ///
    /// Drags from one point of its surface image to another, which selects
    /// text.
    Drag {
        /// The document's surface or tree.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// Where the press lands: pixels from the image's left edge.
        #[usage(value_name = "X1")]
        x1: u32,
        /// Where the press lands: pixels from the image's top edge.
        #[usage(value_name = "Y1")]
        y1: u32,
        /// Where the release lands: pixels from the image's left edge.
        #[usage(value_name = "X2")]
        x2: u32,
        /// Where the release lands: pixels from the image's top edge.
        #[usage(value_name = "Y2")]
        y2: u32,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Type text into a mirrored page's focused field
    Type {
        /// The page's surface or tree.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// The text to insert.
        text: String,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Press one key in a page or window, alone or with others held
    Key {
        /// The page's surface or tree.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// The key, such as `Enter`, `ArrowDown`, `a` or `Control+Shift+Tab`.
        key: String,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Scroll a mirrored page or screen by a delta in surface image pixels
    Scroll {
        /// The document's surface or tree.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// Horizontal pixels; positive scrolls right.
        #[usage(value_name = "DX", allow_negative_numbers)]
        dx: i32,
        /// Vertical pixels; positive scrolls down.
        #[usage(value_name = "DY", allow_negative_numbers)]
        dy: i32,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Paste text into a mirrored page or screen
    ///
    /// A window or display puts the text on the host clipboard and presses
    /// the paste chord.
    Paste {
        /// The document's surface or tree.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// The text to paste.
        text: String,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Print the host clipboard's text, read by a mirrored page's or screen's producer
    Copy {
        /// The document's surface or tree.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
}
