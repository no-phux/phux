use super::{
    Ask, Desk, El, Item, NoticeKind, Tokens, Waiting, footer_hints, notice_words, page_inset, row,
};

/// The chords that decide the picked approval, or clear a waiting row.
const CLEAR_CHORD: &str = if cfg!(any(target_os = "macos", target_os = "ios")) {
    "⌘⌫"
} else {
    "Ctrl+Shift+⌫"
};
const APPROVE_CHORD: &str = if cfg!(any(target_os = "macos", target_os = "ios")) {
    "⌘↩"
} else {
    "Ctrl+Shift+↩"
};

/// The footer keys for what is picked and can be done to it: an approval
/// names its explicit decision chords, never plain Return.
fn item_hints(desk: &Desk, picked: &Item, t: &Tokens) -> El {
    let hints = match picked {
        Item::Approval(_) => footer_hints(&[(APPROVE_CHORD, "approve"), (CLEAR_CHORD, "deny")], t)
            .key("inbox-footer-hints-approval"),
        Item::Terminal(waiting) => terminal_hints(desk, waiting, t),
    };
    hints.transition(crate::ui::motion::swap(t.motion.select, t))
}

fn terminal_hints(desk: &Desk, waiting: &Waiting, t: &Tokens) -> El {
    let empty = desk.inbox.reply.text.trim().is_empty();
    let sends = !empty && waiting.ask.as_ref().is_some_and(Ask::answerable);
    if sends {
        return footer_hints(&[("↩", "send")], t).key("inbox-footer-hints-send");
    }
    if empty {
        return footer_hints(&[("↩", "open"), (CLEAR_CHORD, "clear")], t)
            .key("inbox-footer-hints-open");
    }
    footer_hints(&[("↩", "open")], t).key("inbox-footer-hints-draft")
}

/// The drawer's foot: a notice, or the keys that apply. A phone has no
/// keys to hint, so without a notice it has no foot.
pub(super) fn footer(desk: &Desk, picked: Option<&Item>, empty: bool, t: &Tokens) -> Option<El> {
    let s = &t.space;
    let phone = desk.phone.is_some();
    let foot = row()
        .w_full()
        .px(page_inset(phone, t))
        .py(s.s2)
        .gap(s.s3)
        .items_center();
    match &desk.notice {
        // A phone's confirmation sits in the fixed header (`title`).
        Some(notice) if phone && notice.kind == NoticeKind::Info => None,
        Some(notice) => Some(foot.child(notice_words(notice, t))),
        None if phone => None,
        // Only the hints that apply: nothing to move to or open when empty.
        None => Some(
            foot.child(footer_hints(&[("esc", "close")], t))
                .children((!empty).then(|| {
                    footer_hints(&[("↑↓", "move")], t)
                        .key("inbox-footer-move")
                        .transition(crate::ui::motion::fade(t))
                }))
                .children(picked.map(|item| item_hints(desk, item, t))),
        ),
    }
}
