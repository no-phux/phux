//! A button that is held when its viewer goes away.

use phux_protocol::input::mouse::{MouseAction, MouseButton};
use phux_protocol::v2::client::ViewClose;
use serde_json::json;

use super::{Here, call, look, picture_of, pixels, pointer, says};

/// All of it is one button. Its title says what happened to it.
pub(super) const PAGE: &str = "<!doctype html><title>nothing</title><body style='margin:0'>\
    <button id=b style='width:100vw;height:100vh'>press</button><script>const all = [];\
    for (const what of ['mousedown', 'mouseup', 'click', 'keydown'])\
    (what == 'click' ? b : window).addEventListener(what, () => {\
    all.push(what); document.title = all.join(' ') })</script>";

/// Nobody can let go of it any more, and nobody clicked.
#[test]
#[ignore = "needs a browser, named by CHROME"]
fn a_button_is_let_go_when_its_viewer_leaves() {
    let mut here = Here::new();
    let page = here.open("held");
    let client = &mut here.client;
    says(client, page, "nothing");
    let stream = look(client, page, "image/jpeg", pixels(600, 400, 100));
    picture_of(client, stream, (600, 400));
    pointer(client, stream, MouseAction::Press, MouseButton::Left);
    says(client, page, "mousedown");
    client.send(ViewClose { stream });
    says(client, page, "mousedown mouseup");
    call(client, page, "key", &json!({"key": "F2"})).unwrap();
    says(client, page, "mousedown mouseup keydown");
}
