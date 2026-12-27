//! Sheet rules reserve exactly the device pixels their borders paint.

use super::*;
use rune::{Env, el};

fn sheet(desk: &Desk, cx: &mut Cx<Desk>) -> El {
    let p = tokens_for(cx.system_dark(), desk.settings.theme);
    Sheet::new("sheet", "Sheet", tokens::SheetWidth::Compact, |_| {})
        .foot(el().h(20.0))
        .build(desk, el().h(80.0), &p)
}

fn palette(desk: &Desk, cx: &mut Cx<Desk>) -> El {
    let p = tokens_for(cx.system_dark(), desk.settings.theme);
    super::palette::view(desk, &p, 40.0)
}

fn inbox(desk: &Desk, cx: &mut Cx<Desk>) -> El {
    let p = tokens_for(cx.system_dark(), desk.settings.theme);
    super::inbox::view(desk, &p, 0.0)
}

#[test]
fn sheet_palette_and_inbox_rules_take_whole_device_pixels() {
    type Surface = fn(&Desk, &mut Cx<Desk>) -> El;
    let surfaces: [(Surface, &str); 3] = [(sheet, "sheet"), (palette, "palette"), (inbox, "inbox")];
    for scale in [1.0_f32, 1.25, 1.5, 2.0, 3.0] {
        {
            for (surface, name) in surfaces {
                let desk = crate::test_support::settings_window();
                let mut rt = crate::test_support::runtime(
                    desk,
                    surface,
                    crate::test_support::PHONE,
                    Env::new(false, scale),
                );
                rt.frame(0.0);
                for edge in ["header", "footer"] {
                    let key = format!("{name}-{edge}-rule");
                    if matches!(name, "palette" | "inbox") {
                        // The phone palette groups from search with space
                        // and has no chord footer. This empty phone Inbox
                        // has neither a reply composer nor a footer.
                        assert!(rt.presented(&key).is_none(), "{key}");
                        continue;
                    }
                    let [_, _, w, h] = rt.presented(&key).expect("rule is laid out").0;
                    let expected = scale.floor().max(1.0) / scale;
                    assert!((h - expected).abs() < 0.01, "{key} at {scale}x: {h}");
                    assert!(w > 200.0, "{key} spans its panel: {w}");
                }
            }
        }
    }
}
