//! Without a conversation to resume, the first result must start OpenCode.

use super::*;
use crate::test_support::drive::{settle_ticks, tap};

pub(crate) fn palette_intent() {
    for (size, phone) in [(SIZE, false), (PHONE, true)] {
        let (replica, mut rt) = window(server(), None, size, phone);
        rt.set_system_reduced_motion(true);
        graph(&replica, "/work/project", &[]);
        settle(&mut rt);
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let _catalog = crate::test_support::ui_cycle::hold_plugin_catalog(&mut rt.state);
        rt.update(|d, _| d.toggle_palette());
        settle_ticks(&mut rt);
        rt.key(crate::keys::plain(rune::Key::Text("opencode".into())));
        settle_ticks(&mut rt);
        assert_eq!(rt.state.palette_query.text, "opencode");
        let row = crate::ui::element(&rt, "palette-row-0");
        assert_eq!(
            row.label.as_deref(),
            Some("New OpenCode session"),
            "phone={phone}"
        );
        crate::test_support::assert_no_typing(client(&rt));
        if phone {
            let at = rt.clock;
            tap(&mut rt, "palette-row-0", at);
        } else {
            assert!(row.item_selected);
            rt.key(crate::keys::plain(rune::Key::Enter));
        }
        expect_launch(&mut rt, "/work/project", true);
        assert!(!rt.state.palette_open);
    }
}
