//! A phone's Inbox sits on the list grid every phone page shares.

use super::{Scene, fixture, prepare};
use crate::ui::element;

#[expect(clippy::print_stdout, reason = "the geometry is this test's evidence")]
#[test]
fn phone_inbox_items_share_one_grouped_card_on_the_page_margin() {
    for native in [false, true] {
        let (_, mut rt) = fixture((393, 852), true, 1.0);
        if native {
            rt.state.native = Some(crate::mobile::Platform::test());
        }
        prepare(&mut rt, Scene::Approval, false);
        let items = rt.state.inbox_items();
        assert!(items.len() >= 2, "two items to compare");
        let margin = crate::ui::tokens::phone::page_margin();
        let mut cards = Vec::new();
        for item in &items {
            let row = element(&rt, &super::super::item_key(item));
            println!(
                "native {native} {} {:?}",
                row.key.as_deref().unwrap_or(""),
                row.rect
            );
            assert_eq!(row.rect[0], margin, "{row:?}");
            assert_eq!(row.rect[2], 393.0 - 2.0 * margin, "{row:?}");
            let card = row.path.rsplit_once('/').map(|(card, _)| card.to_owned());
            cards.push(card);
        }
        assert!(
            cards.windows(2).all(|w| w[0] == w[1]),
            "one card: {cards:?}"
        );
        let card = (rt.elements().into_iter())
            .find(|e| Some(&e.path) == cards[0].as_ref())
            .expect("the card");
        assert!(card.fill.a > 0.0, "the card is drawn: {card:?}");
        // The sheet's ground reaches the screen's bottom edge.
        let sheet = element(&rt, "inbox");
        let bottom = if native {
            sheet.rect[1] + sheet.rect[3]
        } else {
            let foot = element(&rt, "inbox-home");
            assert_eq!(foot.fill, sheet.fill, "the foot is the sheet's ground");
            assert!(
                (foot.rect[1] - sheet.rect[1] - sheet.rect[3]).abs() < 0.5,
                "{foot:?}"
            );
            foot.rect[1] + foot.rect[3]
        };
        println!("native {native} sheet {:?} reaches {bottom}", sheet.rect);
        assert!(bottom >= 852.0 - 0.5, "{sheet:?}");
        // The state reads beside who asks, on the name's line.
        let name = (rt.elements().into_iter())
            .find(|e| e.text.as_deref() == Some("Claude — native release verification"))
            .expect("the name");
        let state = (rt.elements().into_iter())
            .find(|e| {
                e.text
                    .as_deref()
                    .is_some_and(|t| t.starts_with("· needs you"))
            })
            .expect("the state beside the name");
        assert!(
            (state.rect[1] - name.rect[1]).abs() < name.rect[3],
            "{state:?} {name:?}"
        );
    }
}
