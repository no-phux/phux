//! The marks laid over panes and the empty places, in both modes: a split
//! with its pane numbers shown, and the phone's empty inbox.

use super::{GALLERY, Locale, Look, PHONE, paint, settle, window_with};

#[test]
fn gallery_pane_chip_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for look in [Look::HouseDark, Look::HouseLight] {
        let tag = look.tag();
        let mut rt = window_with(GALLERY, look.dark(), look.theme(), Locale::En, false, true);
        settle(&mut rt);
        rt.update(|d, _| d.display_panes());
        settle(&mut rt);
        assert!(
            (rt.elements().into_iter()).any(|e| e
                .key
                .as_deref()
                .is_some_and(|k| k.starts_with("pane-number-"))),
            "{tag}: the numbers show"
        );
        paint(gpu, &mut rt, GALLERY, &format!("pane-chips-{tag}"));

        let mut rt = window_with(PHONE, look.dark(), look.theme(), Locale::En, true, false);
        settle(&mut rt);
        rt.update(|d, _| d.toggle_inbox());
        settle(&mut rt);
        paint(gpu, &mut rt, PHONE, &format!("phone-inbox-empty-{tag}"));
    }
}
