//! What a close leaves behind: how long Undo Close can bring it back, and
//! whether a session outlives its last tab.

use super::choice::Choice;
use super::{Category, Row, Spec, always};
use crate::desk::UNDO_CLOSE_SECS;

fn limit_title(secs: u32) -> String {
    match secs {
        0 => "Off".to_owned(),
        s if s < 60 => format!("{s} seconds"),
        60 => "1 minute".to_owned(),
        s => format!("{} minutes", s / 60),
    }
}

pub(super) const UNDO_CLOSE: Spec = Spec {
    category: Category::Terminal,
    title: "Undo Close time limit",
    detail: |d| {
        // A phone has no ⌘: its Undo is the pill a close shows.
        if d.phone.is_some() {
            "How long Undo can bring back a closed pane, tab or session with its program \
             still running. Default 1 minute."
        } else {
            "How long Undo Close (⇧⌘T) can bring back a closed pane, tab or session with its \
             program still running. Default 1 minute."
        }
    },
    aliases: "reopen undo closed tab pane session grace",
    shown: always,
    managed: |_| false,
    row: Row::Choice(Choice {
        key: "settings-undo-close",
        value: |d| limit_title(d.undo_close_secs()),
        options: |_| {
            (UNDO_CLOSE_SECS.iter())
                .map(|secs| (secs.to_string(), limit_title(*secs)))
                .collect()
        },
        current: |d| d.undo_close_secs().to_string(),
        pick: |d, id| {
            if let Ok(secs) = id.parse() {
                d.set_undo_close_secs(secs);
            }
        },
    }),
};

const KEEP: &str = "keep";
const CLOSE: &str = "close";

fn last_tab_title(keep: bool) -> String {
    if keep {
        "Keep session"
    } else {
        "Close session"
    }
    .to_owned()
}

pub(super) const LAST_TAB: Spec = Spec {
    category: Category::Terminal,
    title: "Closing last tab",
    detail: |_| {
        "Close session, or Keep session to leave it open with no tabs and a New tab \
         button. Default Keep session."
    },
    aliases: "empty session last tab keep",
    shown: always,
    managed: |_| false,
    row: Row::Choice(Choice {
        key: "settings-last-tab",
        value: |d| last_tab_title(d.keeps_empty_sessions()),
        options: |_| {
            vec![
                (KEEP.to_owned(), last_tab_title(true)),
                (CLOSE.to_owned(), last_tab_title(false)),
            ]
        },
        current: |d| {
            if d.keeps_empty_sessions() {
                KEEP
            } else {
                CLOSE
            }
            .to_owned()
        },
        pick: |d, id| d.set_keeps_empty_sessions(id == KEEP),
    }),
};
