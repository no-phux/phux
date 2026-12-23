//! The window's icons: one stroke on a 16-point grid, tinted with `.color()`.

use rune::Icon;

macro_rules! icon {
    ($id:ident, $name:literal, $path:literal) => {
        pub(crate) static $id: Icon = Icon {
            name: $name,
            view: 16.0,
            body: concat!(
                r#"<path d=""#,
                $path,
                r#"" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>"#
            ),
        };
    };
}

icon!(
    SETTINGS,
    "phux-settings",
    "M2 4h12M2 8h12M2 12h12M5 2.5v3M11 6.5v3M6 10.5v3"
);
icon!(CLOSE, "phux-close", "M4.5 4.5l7 7M11.5 4.5l-7 7");
icon!(
    PENCIL,
    "phux-pencil",
    "M10.5 3l2.5 2.5-7 7H3.5V10zM9 4.5l2.5 2.5"
);
icon!(PLUS, "phux-plus", "M8 4v8M4 8h8");
icon!(
    CHAT,
    "phux-chat",
    "M3.5 3h9A1.5 1.5 0 0 1 14 4.5v5a1.5 1.5 0 0 1-1.5 1.5H7l-3 2.5V11h-.5A1.5 1.5 0 0 1 2 9.5v-5A1.5 1.5 0 0 1 3.5 3z"
);
icon!(PIN, "phux-pin", "M5 2h6l-1 5 2.5 2v1h-9V9L6 7zM8 10v4");
icon!(
    LOCK,
    "phux-lock",
    "M4.5 7.5h7v6h-7zM5.5 7.5V5.5a2.5 2.5 0 0 1 5 0v2"
);
icon!(CHEVRON, "phux-chevron", "M4.5 6.5L8 10l3.5-3.5");
// A pop-up button's mark: the value opens a menu over it.
icon!(
    CHEVRON_UP_DOWN,
    "phux-chevron-up-down",
    "M5 6l3-3 3 3M5 10l3 3 3-3"
);
icon!(
    CHEVRON_RIGHT,
    "phux-chevron-right",
    "M6.5 4.5L10 8l-3.5 3.5"
);
icon!(
    BRANCH,
    "phux-branch",
    "M5 4.5v7M6.5 8H8a3 3 0 0 0 3-3v-.5M5 1.5a1.5 1.5 0 1 0 0 3 1.5 1.5 0 0 0 0-3M5 11.5a1.5 1.5 0 1 0 0 3 1.5 1.5 0 0 0 0-3M11 1.5a1.5 1.5 0 1 0 0 3 1.5 1.5 0 0 0 0-3"
);
icon!(
    SEARCH,
    "phux-search",
    "M7 11.5a4.5 4.5 0 1 0 0-9 4.5 4.5 0 0 0 0 9zM10.5 10.5l3 3"
);
icon!(
    SIDEBAR,
    "phux-sidebar",
    "M3.5 2.5h9a1 1 0 0 1 1 1v9a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1v-9a1 1 0 0 1 1-1zM6.5 2.5v11"
);
icon!(
    INBOX,
    "phux-inbox",
    "M2.5 9.5h3l1 2h3l1-2h3M4.5 3.5h7l2 6v3a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1v-3z"
);
icon!(CHEVRON_LEFT, "phux-chevron-left", "M9.5 3.5L5 8l4.5 4.5");
icon!(
    MORE,
    "phux-more",
    "M4.5 8a1 1 0 1 1-2 0 1 1 0 0 1 2 0zM9 8a1 1 0 1 1-2 0 1 1 0 0 1 2 0zM13.5 8a1 1 0 1 1-2 0 1 1 0 0 1 2 0z"
);
icon!(
    PAPERCLIP,
    "phux-paperclip",
    "M14.3 7.4L8.2 13.5a4 4 0 0 1-5.7-5.7L8.6 1.7a2.7 2.7 0 0 1 3.8 3.8L6.3 11.6a1.3 1.3 0 0 1-1.9-1.9L10 4"
);
icon!(PROMPT, "phux-prompt", "M3 5l3 3-3 3M8 11.5h5");
icon!(
    RESOURCE,
    "phux-resource",
    "M8 2l5.5 3v6L8 14l-5.5-3V5zM2.5 5L8 8l5.5-3M8 8v6"
);
icon!(
    DOCUMENT,
    "phux-document",
    "M4 2.5h5l3 3v8H4zM9 2.5v3h3M6 8h4M6 10.5h4"
);
icon!(TREE, "phux-tree", "M3 3h4v3H3zM9 10h4v3H9zM5 6v5.5h4");
icon!(
    KEYBOARD,
    "phux-keyboard",
    "M2.5 4.5h11a1 1 0 0 1 1 1v5a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1v-5a1 1 0 0 1 1-1zM4.5 7h.01M7 7h.01M9 7h.01M11.5 7h.01M5.5 9.5h5M6 14l2 1.5 2-1.5"
);
// The same keyboard with the chevron up: the toggle's "show" state.
icon!(
    KEYBOARD_SHOW,
    "phux-keyboard-show",
    "M2.5 4.5h11a1 1 0 0 1 1 1v5a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1v-5a1 1 0 0 1 1-1zM4.5 7h.01M7 7h.01M9 7h.01M11.5 7h.01M5.5 9.5h5M6 15.5l2-1.5 2 1.5"
);
icon!(
    PAD,
    "phux-pad",
    "M8 1.5l1.8 2H6.2zM8 14.5l1.8-2H6.2zM1.5 8l2-1.8v3.6zM14.5 8l-2-1.8v3.6zM8 10a2 2 0 1 0 0-4 2 2 0 0 0 0 4z"
);
icon!(SHIFT, "phux-shift", "M8 2.5l5.5 6H10.5v5h-5v-5H2.5z");
icon!(
    BACKSPACE,
    "phux-backspace",
    "M5.5 3.5h8a1 1 0 0 1 1 1v7a1 1 0 0 1-1 1h-8L1.5 8zM7.5 6l4 4M11.5 6l-4 4"
);
icon!(
    RETURN,
    "phux-return",
    "M13 3.5v5a1 1 0 0 1-1 1H3.5M6 6.5l-3 3 3 3"
);
icon!(SESSIONS, "phux-sessions", "M4 2h8v2H4zM2 5h12v9H2zM4 8h8");
icon!(
    UNDO,
    "phux-undo",
    "M6 3.5L3 6.5l3 3M3 6.5h6.5a3.5 3.5 0 0 1 0 7H7"
);
icon!(CHECK, "phux-check", "M3.5 8.5l3 3 6-7");
icon!(ARROW_UP, "phux-arrow-up", "M8 13V3M4 7l4-4 4 4");
icon!(ARROW_DOWN, "phux-arrow-down", "M8 3v10M4 9l4 4 4-4");
icon!(
    AWAKE,
    "phux-awake",
    "M3 6.5h8V10a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3zM11 7.5h1a1.5 1.5 0 0 1 0 3h-1M6 2.5v2M8.5 2.5v2"
);
icon!(BOLT, "phux-bolt", "M9 2L3.5 9h4L7 14l5.5-7h-4z");
icon!(
    WINDOW,
    "phux-window",
    "M3.5 3h9a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1zM2.5 6h11"
);
icon!(
    FOLDER,
    "phux-folder",
    "M2.5 4.5a1 1 0 0 1 1-1h2.5L7.5 5h5a1 1 0 0 1 1 1v5.5a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1z"
);
icon!(ARROW_LEFT, "phux-arrow-left", "M13 8H3M7 4L3 8l4 4");
icon!(ARROW_RIGHT, "phux-arrow-right", "M3 8h10M9 4l4 4-4 4");
icon!(
    REFRESH,
    "phux-refresh",
    "M13 8a5 5 0 1 1-1.5-3.6M13 2.5v3h-3"
);
// The command key: a palette row with no glyph of its own.
icon!(
    COMMAND,
    "phux-command",
    "M6 6h4v4H6zM6 6V4.5a1.5 1.5 0 1 0-1.5 1.5H6M10 6V4.5a1.5 1.5 0 1 1 1.5 1.5H10M6 10v1.5a1.5 1.5 0 1 1-1.5-1.5H6M10 10v1.5a1.5 1.5 0 1 0 1.5-1.5H10"
);
icon!(
    CAMERA,
    "phux-camera",
    "M2.5 5.5a1 1 0 0 1 1-1h2l1-1.5h3l1 1.5h2a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1zM8 10.5a2 2 0 1 0 0-4 2 2 0 0 0 0 4z"
);
icon!(
    PUZZLE,
    "phux-puzzle",
    "M3 5.5h2.5a1.5 1.5 0 1 1 3 0H11v2.5a1.5 1.5 0 1 1 0 3V13H3z"
);
icon!(
    HAND,
    "phux-hand",
    "M5.5 8V3.5a1 1 0 0 1 2 0V7.5M7.5 7V2.5a1 1 0 0 1 2 0V7.5M9.5 7.5V3.5a1 1 0 0 1 2 0V9.5c0 2.5-1.5 4.5-4 4.5S4 12.5 3 10.5L2 8.5a1 1 0 0 1 1.7-1L5.5 9.5"
);
icon!(
    BRING,
    "phux-bring",
    "M1.5 8h1M4 8h1M6.5 8h7M10.5 4.5L14 8l-3.5 3.5"
);
icon!(
    SKIP,
    "phux-skip",
    "M8 14a6 6 0 1 0 0-12 6 6 0 0 0 0 12zM3.8 3.8l8.4 8.4"
);
icon!(
    PALETTE,
    "phux-palette",
    "M8 14a6 6 0 1 1 6-6c0 1.5-1 2.5-2.5 2.5H10a1.2 1.2 0 0 0-.8 2.1c.4.4.3 1.4-1.2 1.4zM5 7h.01M7 4.8h.01M10 5h.01"
);

icon!(
    MACHINES,
    "phux-machines",
    "M2.5 3h11v4h-11zM2.5 9h11v4h-11zM5 5h.01M5 11h.01"
);
icon!(
    BELL,
    "phux-bell",
    "M4 11.5V7a4 4 0 0 1 8 0v4.5l1 1H3zM6.5 14h3"
);

icon!(
    CLIPBOARD,
    "phux-clipboard",
    "M6 2.5h4v2H6zM10 3.5h1.5a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1h-7a1 1 0 0 1-1-1v-8a1 1 0 0 1 1-1H6M6 8h4M6 10.5h2.5"
);
icon!(
    SPLIT_RIGHT,
    "phux-split-right",
    "M3.5 2.5h9a1 1 0 0 1 1 1v9a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1v-9a1 1 0 0 1 1-1zM8 2.5v11"
);
icon!(
    SPLIT_DOWN,
    "phux-split-down",
    "M3.5 2.5h9a1 1 0 0 1 1 1v9a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1v-9a1 1 0 0 1 1-1zM2.5 8h11"
);
icon!(
    ZOOM,
    "phux-zoom",
    "M2.5 6V2.5H6M10 2.5h3.5V6M13.5 10v3.5H10M6 13.5H2.5V10"
);
icon!(
    UNZOOM,
    "phux-unzoom",
    "M6 2.5V6H2.5M10 2.5V6h3.5M13.5 10H10v3.5M2.5 10H6v3.5"
);
icon!(
    TEXT_SIZE,
    "phux-text-size",
    "M1.5 13l3.5-9 3.5 9M2.7 10h4.6M9 13l2.5-6 2.5 6M9.8 11h3.4"
);

/// A mark drawn from filled shapes rather than one stroke.
macro_rules! shape {
    ($id:ident, $name:literal, $body:literal) => {
        pub(crate) static $id: Icon = Icon {
            name: $name,
            view: 16.0,
            body: $body,
        };
    };
}

// The status ladder's marks: shape carries the state, so each still
// reads in monochrome. `done` (seen) and `idle` share the ring; their words
// tell them apart.
shape!(
    STATUS_NEEDS_YOU,
    "phux-status-needs-you",
    r#"<circle cx="8" cy="8" r="4.5" fill="currentColor"/>"#
);
icon!(
    STATUS_FAILED,
    "phux-status-failed",
    "M4.75 4.75l6.5 6.5M11.25 4.75l-6.5 6.5"
);
// `done` is the check (`✓`), drawn heavier than the window's strokes:
// the ladder draws it bold.
shape!(
    STATUS_DONE,
    "phux-status-done",
    r#"<path d="M3.75 8.25l2.75 2.75 5.75-6.25" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/>"#
);
// `working` is the quarter pie (`◔`): a ring under way.
shape!(
    STATUS_WORKING,
    "phux-status-working",
    r#"<circle cx="8" cy="8" r="4.3" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M8 8V3.7a4.3 4.3 0 0 1 4.3 4.3z" fill="currentColor"/>"#
);
shape!(
    STATUS_QUIET,
    "phux-status-quiet",
    r#"<circle cx="8" cy="8" r="4.3" fill="none" stroke="currentColor" stroke-width="1.4"/>"#
);
// The dotted ring as eight dots on the ring's radius: Rune's rasteriser
// draws a dashed stroke solid, which would read as the quiet ring.
shape!(
    STATUS_UNKNOWN,
    "phux-status-unknown",
    r#"<circle cx="8" cy="3.7" r="0.8" fill="currentColor"/><circle cx="11.04" cy="4.96" r="0.8" fill="currentColor"/><circle cx="12.3" cy="8" r="0.8" fill="currentColor"/><circle cx="11.04" cy="11.04" r="0.8" fill="currentColor"/><circle cx="8" cy="12.3" r="0.8" fill="currentColor"/><circle cx="4.96" cy="11.04" r="0.8" fill="currentColor"/><circle cx="3.7" cy="8" r="0.8" fill="currentColor"/><circle cx="4.96" cy="4.96" r="0.8" fill="currentColor"/>"#
);
icon!(STATUS_ENDED, "phux-status-ended", "M4.5 8h7");
