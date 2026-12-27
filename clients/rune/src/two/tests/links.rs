//! A tap on a link.

use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::Duration;

use phux_client::blocks::Tries;
use phux_client::blocks::forward::Ports;
use phux_client_runtime::Target;
use rune::TouchPhase;

use super::{Phone, typed};
use crate::mobile::Platform;

const SOON: Duration = Duration::from_secs(20);

impl Phone {
    /// Tap the letter in this column and row of the picture.
    fn tap_letter(&mut self, column: f32, row: f32) {
        let ([left, top, ..], _) = self.rt.presented("phone-two-stage").unwrap();
        let metrics = self.rt.state.metrics();
        let x = left + (column + 0.5) * metrics.cell_w;
        let y = top + (row + 0.5) * metrics.cell_h;
        self.clock += 1.0;
        let at = self.clock;
        crate::mobile::touch(&mut self.rt, 1, TouchPhase::Started, x, y, at);
        crate::mobile::touch(&mut self.rt, 1, TouchPhase::Ended, x, y, at + 0.05);
        self.turn();
    }

    fn said(&self) -> &str {
        crate::test_support::notice(&self.rt.state)
    }
}

#[test]
fn a_tap_on_a_link_opens_it_and_one_beside_it_does_not() {
    let mut phone = Phone::showing("see https://phux.sh/docs now");
    phone.tap_letter(8.0, 0.0);
    assert_eq!(phone.rt.take_url_requests(), ["https://phux.sh/docs"]);
    assert!(!phone.rt.state.phone.as_ref().unwrap().keyboard);
    phone.tap_letter(1.0, 0.0);
    assert!(phone.rt.take_url_requests().is_empty());
    assert!(phone.rt.state.phone.as_ref().unwrap().keyboard);
}

/// Also in a program that takes the pointer, which hears nothing of it.
#[test]
fn a_link_in_a_program_that_takes_the_pointer_opens() {
    let mut phone = Phone::showing("\x1b[?1000h\x1b[?1006hhttps://phux.sh");
    let _ = phone.scene.asked();
    phone.tap_letter(3.0, 0.0);
    assert_eq!(phone.rt.take_url_requests(), ["https://phux.sh"]);
    assert!(typed(&phone.scene.asked()).is_empty());
}

#[test]
fn a_file_of_the_computer_is_not_looked_for_on_the_phone() {
    let mut phone = Phone::showing("file:///etc/hosts");
    phone.tap_letter(3.0, 0.0);
    assert!(phone.rt.take_url_requests().is_empty());
    assert!(phone.said().contains("on another host"), "{}", phone.said());
}

/// It stays in the app, as the system would stop a forward behind its own
/// browser.
#[test]
fn a_page_of_the_computer_gets_a_port_here_and_stays_in_the_app() {
    let mut phone = Phone::showing("ready on http://localhost:5173/app");
    phone.tap_letter(12.0, 0.0);
    assert!(
        phone.said().starts_with("Not connected"),
        "no way there yet"
    );

    let (wakes, waits) = channel();
    phone.rt.update(|desk, _| {
        desk.native = Some(Platform::test());
        let on = desk.phone.as_mut().unwrap().two_mut().unwrap();
        let wake = Arc::new(move || wakes.send(()).unwrap_or_default());
        let nowhere = Target::ws("ws://127.0.0.1:1");
        on.ports = Ports::new(nowhere, "phone", Tries::default(), wake).ok();
    });
    phone.tap_letter(12.0, 0.0);
    let desk = &mut phone.rt.state;
    let urls = std::mem::take(&mut desk.native.as_mut().unwrap().in_app_urls);
    let local = desk.on_two().unwrap().ports.as_ref().unwrap().list();
    let port = local[0].local.port();
    assert_eq!(urls, [format!("http://localhost:{port}/app")]);
    assert_eq!(local[0].remote.port, 5173);
    while !phone.said().starts_with("Couldn't load from studio") {
        waits.recv_timeout(SOON).unwrap();
        phone.turn();
    }
}
