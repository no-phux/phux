//! Which of two servers the phone shows, without being told.

use phux_client::blocks::State;

use super::{BUILD, Phone};
use crate::desk::Desk;
use crate::desk::phone::two::Aside;

impl Phone {
    fn aside(&self) -> Option<Aside> {
        let phone = self.rt.state.phone.as_ref().unwrap();
        phone.two().unwrap().aside
    }
}

#[test]
fn the_older_view_is_there_while_only_that_server_is() {
    let mut phone = Phone::showing(BUILD);
    phone.scene.goes(State::Old);
    phone.turn();
    assert_eq!(phone.aside(), Some(Aside::OnlyOld));
    assert!(!phone.rt.state.shows_two());
    phone.scene.comes();
    phone.turn();
    assert_eq!(phone.aside(), None);
    assert!(phone.rt.state.shows_two());
}

#[test]
fn who_chose_the_older_sessions_stays_there_until_they_go_back() {
    let mut phone = Phone::showing(BUILD);
    phone.does(|desk| desk.show_old(Aside::Chosen));
    let looking = State::Looking { why: None };
    phone.scene.goes(looking);
    phone.turn();
    phone.scene.comes();
    phone.turn();
    assert_eq!(phone.aside(), Some(Aside::Chosen));
    assert!(
        phone
            .rt
            .state
            .older_sessions()
            .iter()
            .any(|name| name == "studio")
    );
    phone.does(Desk::show_new);
    assert_eq!(phone.aside(), None);
    assert!(phone.rt.state.older_sessions().is_empty());
}
