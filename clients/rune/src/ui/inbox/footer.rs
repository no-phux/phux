use super::{Desk, El, NoticeKind, Tokens, notice_words, page_inset, row};

/// The drawer's foot: a notice, or the keys that apply. A phone has no
/// keys to hint, so without a notice it has no foot.
pub(super) fn footer(desk: &Desk, t: &Tokens) -> Option<El> {
    let s = &t.space;
    let foot = row()
        .w_full()
        .px(page_inset())
        .py(s.s2)
        .gap(s.s3)
        .items_center();
    match &desk.notice {
        // A phone's confirmation sits in the fixed header (`title`).
        Some(notice) if notice.kind == NoticeKind::Info => None,
        Some(notice) => Some(foot.child(notice_words(notice, t))),
        None => None,
    }
}
