//! The switcher: what each session shows, before the person goes there.

use phux_protocol::v2::client::FromClient;
use phux_protocol::v2::terminal::GET_SCREEN;

use super::{BUILD, Phone};
use crate::desk::Desk;
use crate::desk::phone::previews::Picture;

impl Phone {
    fn card(&self) -> (String, String, Picture) {
        let desk = &self.rt.state;
        let (session, ..) = desk.previewed().unwrap();
        let page = desk.phone.as_ref().unwrap().switcher.as_ref().unwrap();
        (session.name, page.caption.clone(), desk.switcher_picture())
    }

    /// The screens that were asked for since.
    fn reads(&self) -> Vec<u32> {
        let (_, said) = self.scene.asked();
        let reads = said.into_iter().filter_map(|message| match message {
            FromClient::BlockRead(read) if read.method == GET_SCREEN => Some(read.request_id),
            _ => None,
        });
        reads.collect()
    }

    /// Its shell on the screen, and the switcher at the other session.
    fn looks_at_another() -> Self {
        let mut phone = Self::showing(BUILD);
        phone.scene.makes("deploy");
        phone.scene.tell();
        phone.turn();
        phone.tap("phone-place");
        let (name, caption, picture) = phone.card();
        assert_eq!((name.as_str(), caption.as_str()), ("release", "build"));
        assert!(matches!(picture, Picture::Shown { live: true, .. }));
        assert!(phone.reads().is_empty(), "it is on the screen");
        phone.tap("phone-switcher-next");
        phone.turn();
        phone
    }
}

#[test]
fn a_session_is_seen_before_the_person_goes_there() {
    let mut phone = Phone::looks_at_another();
    let (name, caption, picture) = phone.card();
    assert_eq!((name.as_str(), caption.as_str()), ("deploy", "zsh"));
    assert!(matches!(picture, Picture::Waiting));
    let [asked] = phone.reads().try_into().unwrap();
    let screen = serde_json::json!({ "cols": 40, "rows": 12, "lines": ["$ make deploy", "done"] });
    phone.scene.answers(asked, &screen);
    phone.turn();
    let (.., picture) = phone.card();
    assert!(matches!(picture, Picture::Shown { live: false, .. }));
    phone.picture("switcher");

    // One look is one read, and the way back needs none.
    phone.tap("phone-switcher-prev");
    phone.turn();
    phone.tap("phone-switcher-next");
    phone.turn();
    assert!(phone.reads().is_empty());

    let before = phone.shown();
    phone.does(Desk::confirm_phone_switcher);
    assert_ne!(phone.shown(), before);
    assert!(phone.rt.state.phone_page().is_none());
}

#[test]
fn a_session_without_a_picture_can_still_be_opened() {
    let mut phone = Phone::looks_at_another();
    let [asked] = phone.reads().try_into().unwrap();
    phone.scene.refuses(asked, "it has no method GET_SCREEN");
    phone.turn();
    assert!(matches!(phone.card().2, Picture::Missing));
    assert!(phone.rt.state.notice.is_none(), "nobody asked by hand");
}
