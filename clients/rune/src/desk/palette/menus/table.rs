//! The menu bar as a table: which commands each menu holds, in groups.

use crate::keys::Shortcut;

/// One row of a menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Row {
    /// A command from the command table.
    Do(Shortcut),
    /// A separator between groups.
    Line,
    /// The Find submenu ([`FIND`]).
    Find,
}

/// One menu of the bar: its name (`None` is the app menu), the native item
/// its rows follow, and the rows.
pub(super) struct Menu {
    pub name: Option<&'static str>,
    pub after: Option<&'static str>,
    pub rows: &'static [Row],
}

use Row::{Do, Find, Line};
use Shortcut as S;

/// Edit ▸ Find, as every Mac app files it.
pub(super) const FIND: &[Shortcut] = &[S::Find, S::FindNext, S::FindPrevious, S::FindSelection];

/// The bar, on top of the Edit and Window menus Rune adds.
pub(super) const MENUS: &[Menu] = &[
    Menu {
        name: None,
        after: None,
        rows: &[Do(S::Settings), Do(S::CheckForUpdates)],
    },
    Menu {
        name: Some("File"),
        after: None,
        rows: &[
            Do(S::NewTerminal),
            Do(S::NewWindow),
            Do(S::NewSession),
            Line,
            Do(S::SwitchSession),
            Do(S::NextSession),
            Do(S::PreviousSession),
            Line,
            Do(S::CloseTerminal),
            Do(S::CloseTab),
            Do(S::CloseSession),
            Do(S::ReopenClosedTab),
            Line,
            Do(S::RestoreSessions),
            Do(S::ReviewRawRelaunch),
            Line,
            Do(S::LockTab),
        ],
    },
    // After Rune's Select All: a separator, Find, then the terminal's own
    // ways to pick text out.
    Menu {
        name: Some("Edit"),
        after: Some("selectAll:"),
        rows: &[Line, Find, Line, Do(S::CopyMode), Do(S::InsertPath)],
    },
    Menu {
        name: Some("View"),
        after: None,
        rows: &[
            Do(S::ToggleSidebar),
            Do(S::ToggleFullScreen),
            Do(S::ZoomPane),
            Line,
            Do(S::ZoomIn),
            Do(S::ZoomOut),
            Do(S::ZoomReset),
            Line,
            Do(S::InterfaceBigger),
            Do(S::InterfaceSmaller),
            Do(S::InterfaceReset),
            Line,
            Do(S::Palette),
            Do(S::Inbox),
            Do(S::Galaxy),
        ],
    },
    Menu {
        name: Some("Terminal"),
        after: None,
        rows: &[
            Do(S::SplitRight),
            Do(S::SplitDown),
            Do(S::SplitOnHost),
            Line,
            Do(S::NextTerminal),
            Do(S::PreviousTerminal),
            Do(S::NextSplitTab),
            Do(S::PreviousSplitTab),
            Do(S::NextTerminalInSession),
            Do(S::PreviousTerminalInSession),
            Line,
            Do(S::PromptUp),
            Do(S::PromptDown),
            Do(S::ScrollToBottom),
            Line,
            Do(S::Screenshot),
            Do(S::QuickLook),
        ],
    },
    // After Rune's Close, before the window list AppKit keeps at the end.
    Menu {
        name: Some("Window"),
        after: Some("performClose:"),
        rows: &[
            Line,
            Do(S::NextTab),
            Do(S::PreviousTab),
            Line,
            Do(S::JumpToAttention),
        ],
    },
    Menu {
        name: Some("Help"),
        after: None,
        rows: &[
            Do(S::GetStarted),
            Do(S::ManagePermissions),
            Line,
            Do(S::KeyboardShortcuts),
            Do(S::EssentialShortcuts),
            // Developer mode only (`keys::developer_only`).
            Line,
            Do(S::CopyConfig),
        ],
    },
];
