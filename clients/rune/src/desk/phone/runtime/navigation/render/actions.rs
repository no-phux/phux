//! Complete action names and recovery paths at the phone's actual text sizes.
use super::*;

mod behavior;
mod casing;
mod disclosure;
mod page_header;

const SIZES: [((u32, u32), bool); 6] = [
    ((320, 568), false),
    ((393, 852), false),
    ((320, 478), true),
    ((393, 759), true),
    ((320, 340), true),
    ((393, 480), true),
];
const TEXT: [(&str, &str); 2] = [
    ("standard", "UICTContentSizeCategoryL"),
    ("ax5", "UICTContentSizeCategoryAccessibilityXXXL"),
];

fn scene(
    size: (u32, u32),
    native: bool,
    category: &str,
    light: bool,
) -> (std::sync::Arc<Client>, Runtime<Desk>) {
    let (client, mut rt) = fixture();
    client
        .feed(phux_wire_fixtures::output(
            &ResourceId::local(1),
            1,
            if light {
                b"\x1b]10;#202124\x07\x1b]11;#f5f6f8\x07"
            } else {
                b"\x1b]10;#e2e3e8\x07\x1b]11;#141519\x07"
            },
        ))
        .unwrap();
    detailed_inventory(&mut rt);
    rt.set_viewport((size.0 as f32, size.1 as f32), 2.0);
    rt.set_system_reduced_motion(true);
    rt.update(|d, tx| {
        if native {
            d.native = Some(crate::mobile::Platform::test());
        }
        // Supply real close targets so the all-actions keyboard traversal
        // covers enabled closes; unavailable targets have their own test.
        for session in &mut d.connection.topology.as_mut().unwrap().sessions {
            session.key =
                phux_protocol::ids::SessionKey::new([u8::try_from(session.id).unwrap(); 16]);
        }
        d.connection.tabs.list = vec![crate::desk::Tab {
            id: [1; 16],
            name: "terminal".into(),
            resources: vec![ResourceId::local(1)],
            active: true,
            locked: false,
        }];
        d.settings.theme = light.then(|| crate::theme::find("phux-light").unwrap());
        d.set_accessibility(false, category);
        d.open_phone_actions();
        tx.instant();
    });
    settle_for_snapshot(&mut rt);
    (client, rt)
}

#[test]
fn phone_actions_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for (size, native) in SIZES {
        for (text, category) in TEXT {
            for (appearance, light) in [("dark", false), ("light", true)] {
                action_frames(gpu, size, native, text, category, appearance, light);
            }
        }
    }
}

fn action_frames(
    gpu: &rune::render::Gpu,
    size: (u32, u32),
    native: bool,
    text: &str,
    category: &str,
    appearance: &str,
    light: bool,
) {
    let (client, mut rt) = scene(size, native, category, light);
    let mut renderer = app_renderer(gpu);
    for (state, focus) in [
        ("top", None),
        ("find", Some("phone-action-Find")),
        ("rename", Some("phone-action-RenameSession")),
        ("machine", Some("phone-action-Machines")),
        ("news", Some("phone-action-news")),
        ("close", Some("phone-action-CloseTerminal")),
        ("back", Some("phone-navigation-close")),
        ("bottom", None),
        ("disabled", None),
    ] {
        rt.update(|d, tx| {
            if state == "bottom" {
                tx.scroll_to_instant("phone-actions-list", 0.0, 100_000.0);
            }
            if state == "disabled" {
                d.connection.shown = None;
                tx.blur();
                tx.scroll_to_instant("phone-actions-list", 0.0, 0.0);
            }
            tx.instant();
        });
        if let Some(key) = focus {
            super::super::canvas::focus_by_tab(&mut rt, key);
        }
        renderer.snap(
            &mut rt,
            (size.0 * 2, size.1 * 2),
            &format!(
                "actions-{state}-{appearance}-{text}-native-{native}-{}x{}-2x",
                size.0, size.1
            ),
        );
    }
    no_terminal_input(&client);
}
