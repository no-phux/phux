//! Rune's own host (Android): Rune draws every control and menu the iOS
//! host draws natively, and the app answers its system requests itself.

use super::*;
use crate::desk::phone::navigation::Held;
use crate::mobile::{HostKind, Platform, rune_host};
use crate::ui::element;
use rune::{BackGestureEvent, Key};

fn hosted_by(rt: &mut Runtime<Desk>, host: HostKind) {
    rt.update(|d, tx| {
        let target = phux_client_runtime::Target::uds("/tmp/not-used");
        d.native = Some(Platform::new(target, host));
        tx.instant();
    });
    settle_ticks(rt);
}

fn rune_hosted() -> (std::sync::Arc<Client>, Runtime<Desk>) {
    let (client, mut rt) = detailed();
    hosted_by(&mut rt, HostKind::Rune);
    (client, rt)
}

fn serve(rt: &mut Runtime<Desk>) {
    rt.update(|d, tx| {
        rune_host::serve(d, tx);
    });
    settle_ticks(rt);
}

fn sessions(rt: &mut Runtime<Desk>) {
    rt.set_system_reduced_motion(true);
    rt.update(|d, tx| {
        d.open_phone_sessions();
        tx.instant();
    });
    settle_ticks(rt);
}

fn keyboard(rt: &mut Runtime<Desk>, wanted: bool) {
    rt.update(|d, tx| {
        d.phone.keyboard = wanted;
        tx.instant();
    });
    settle_ticks(rt);
}

fn pasted(client: &Client) -> String {
    format!("{:?}", crate::test_support::sent(client))
}

#[test]
fn rune_draws_the_controls_the_ios_host_draws_as_glass() {
    let (_, mut native) = detailed();
    hosted_by(&mut native, HostKind::Native);
    let exported = crate::mobile::controls(&native);
    assert!(
        exported.as_array().is_some_and(|c| !c.is_empty()),
        "the iOS host still draws its glass"
    );
    let (_, rt) = rune_hosted();
    assert_eq!(crate::mobile::controls(&rt), serde_json::json!([]));
    let noted = rt.state.native.as_ref().unwrap().controls.borrow().len();
    assert_eq!(noted, 0, "nothing is noted for a host to draw");
    let back = element(&rt, "phone-back");
    assert!(
        back.fill.a > 0.0,
        "Rune paints the top bar's face: {back:?}"
    );
}

#[test]
fn rune_draws_a_held_rows_menu_and_escape_closes_it() {
    let (_, mut rt) = rune_hosted();
    sessions(&mut rt);
    tap(&mut rt, "phone-session-more-1", 0.1);
    let phone = &rt.state.phone;
    assert_eq!(
        phone.menu.as_ref().map(|m| m.held.clone()),
        Some(Held::Session(1))
    );
    assert!(
        phone.menu.as_ref().unwrap().source.is_none(),
        "no native host answers it"
    );
    assert!(rt.find("phone-menu").is_some(), "Rune draws the menu");
    assert!(rt.state.native.as_ref().unwrap().held_menu.is_none());
    rt.key(crate::keys::plain(Key::Escape));
    settle_ticks(&mut rt);
    assert!(rt.find("phone-menu").is_none());
    assert_eq!(
        rt.state.phone_page(),
        Some(Page::Sessions),
        "the page stays"
    );
}

#[test]
fn a_paste_reads_the_system_clipboard_in_process() {
    let (client, mut rt) = rune_hosted();
    let board = rune::clipboard::memory();
    board.set_text("echo from the clipboard");
    rt.use_clipboard(&board);
    let _ = client.take_outbound();
    rt.update(Desk::paste_clipboard);
    serve(&mut rt);
    assert!(
        !rt.state.native.as_ref().unwrap().paste_requested,
        "served once"
    );
    // The wire redacts what was pasted; its length is the clipboard's.
    let sent = pasted(&client);
    assert!(
        sent.contains("Paste(PasteEvent { trust: Trusted, data_len: 23 })"),
        "{sent}"
    );
}

#[test]
fn a_delayed_clipboard_read_cannot_follow_the_keyboard_to_another_pane() {
    let (client, mut rt) = rune_hosted();
    let board = rune::clipboard::memory();
    board.set_text("private\ntext");
    rt.use_clipboard(&board);
    let _ = client.take_outbound();
    rt.update(|d, tx| {
        d.paste_clipboard(tx);
        assert!(rune_host::serve(d, tx));
        let shown = d.connection.shown.as_mut().unwrap();
        assert_ne!(shown.resource, ResourceId::local(2));
        shown.resource = ResourceId::local(2);
    });
    settle_ticks(&mut rt);
    assert!(rt.state.pending.is_none());
    assert!(!pasted(&client).contains("Paste("));
    assert!(crate::test_support::notice(&rt.state).contains("Paste expired"));
}

#[test]
fn copies_and_links_are_left_to_rune_and_forwarded_links_open_there() {
    let (_, mut rt) = rune_hosted();
    let board = rune::clipboard::memory();
    rt.use_clipboard(&board);
    rt.update(|d, tx| {
        tx.copy("selected words".to_owned());
        let native = d.native.as_mut().unwrap();
        native.in_app_urls.push("http://localhost:5173/".to_owned());
        rune_host::serve(d, tx);
    });
    settle_ticks(&mut rt);
    assert_eq!(
        board.text().as_deref().map(String::as_str),
        Some("selected words"),
        "Rune's own clipboard takes the copy"
    );
    assert_eq!(rt.take_url_requests(), ["http://localhost:5173/"]);
    assert!(rt.state.native.as_ref().unwrap().in_app_urls.is_empty());
}

#[test]
fn the_terminal_holds_the_input_method_only_while_it_asks_for_a_keyboard() {
    let (_, mut rt) = rune_hosted();
    keyboard(&mut rt, true);
    assert!(rt.find("ime-caret").is_some(), "raises the soft keyboard");
    assert!(rt.find("phone-keyboard").is_none(), "no drawn keyboard");
    keyboard(&mut rt, false);
    assert!(rt.find("ime-caret").is_none(), "lets the soft keyboard go");
    // The iOS host's caret is unchanged: UIKit owns its keyboard.
    hosted_by(&mut rt, HostKind::Native);
    assert!(rt.find("ime-caret").is_some());
}

#[test]
fn the_phone_rides_rune_s_keyboard_and_follows_the_system_lowering_it() {
    let (_, mut rt) = rune_hosted();
    keyboard(&mut rt, true);
    rt.set_keyboard_inset(300.0);
    settle_ticks(&mut rt);
    let inset = rt.state.phone.ride.inset();
    assert!(
        (inset - 300.0).abs() < 0.5,
        "the layout leaves its room: {inset}"
    );
    assert!(rt.find("phone-accessory").is_some(), "the key bar rides it");
    rt.set_keyboard_inset(0.0);
    settle_ticks(&mut rt);
    serve(&mut rt);
    assert!(!rt.state.phone.keyboard, "the wish follows");
    assert!(rt.find("ime-caret").is_none());
}

/// Android 15 reports no keyboard for a frame when the phone turns, then
/// brings it back: nobody put it away.
#[test]
fn a_turn_keeps_the_terminals_keyboard() {
    let (_, mut rt) = rune_hosted();
    keyboard(&mut rt, true);
    rt.set_keyboard_inset(336.0);
    settle_ticks(&mut rt);
    rt.set_viewport((852.0, 393.0), 2.0);
    rt.set_keyboard_inset(0.0);
    settle_ticks(&mut rt);
    serve(&mut rt);
    assert!(rt.state.phone.keyboard, "the terminal still asks");
    rt.set_keyboard_inset(261.0);
    settle_ticks(&mut rt);
    // Put away afterwards, it stays away.
    rt.set_keyboard_inset(0.0);
    settle_ticks(&mut rt);
    serve(&mut rt);
    assert!(!rt.state.phone.keyboard, "the wish follows");
}

/// Android slides the keyboard a pixel at a time, so its last step down can
/// be under half a point (0.4 at 420 dpi). The edge still lands on the floor:
/// left above it, every later tap looked like a keyboard put away again.
#[test]
fn a_tap_raises_the_keyboard_after_a_slide_that_ended_on_a_fraction() {
    let (_, mut rt) = rune_hosted();
    keyboard(&mut rt, true);
    for inset in [300.0, 0.4, 0.0] {
        rt.set_keyboard_inset(inset);
        settle_ticks(&mut rt);
    }
    serve(&mut rt);
    assert!(!rt.state.phone.keyboard, "put away");
    keyboard(&mut rt, true);
    serve(&mut rt);
    assert!(rt.state.phone.keyboard, "the tap's wish stands");
    assert!(rt.find("ime-caret").is_some(), "raises the soft keyboard");
}

#[test]
fn back_closes_what_is_open_and_otherwise_leaves_without_typing() {
    let (client, mut rt) = rune_hosted();
    sessions(&mut rt);
    let mut consumed = None;
    rt.update(|d, tx| consumed = Some(rune_host::back(d, BackGestureEvent::Committed, tx)));
    assert_eq!(consumed, Some(false), "Rune's Escape closes the page");
    let mut escaped = None;
    let escape = crate::keys::plain(Key::Escape);
    rt.update(|d, tx| escaped = Some(rune_host::key(d, &escape, tx)));
    settle_ticks(&mut rt);
    assert_eq!(escaped, Some(true));
    assert_eq!(rt.state.phone_page(), None);
    let _ = client.take_outbound();
    rt.update(|d, tx| consumed = Some(rune_host::back(d, BackGestureEvent::Committed, tx)));
    rt.update(|d, tx| escaped = Some(rune_host::key(d, &escape, tx)));
    settle_ticks(&mut rt);
    assert_eq!(
        (consumed, escaped),
        (Some(false), Some(false)),
        "Android leaves"
    );
    crate::test_support::no_terminal_input(&rt.state);
    // A hardware Esc after it still reaches the terminal.
    rt.update(|d, tx| escaped = Some(rune_host::key(d, &escape, tx)));
    assert_eq!(escaped, Some(true));
}

#[test]
fn the_phone_stays_inside_the_systems_bars() {
    let (_, mut rt) = rune_hosted();
    rt.set_system_reduced_motion(true);
    rt.set_safe_area([52.0, 0.0, 24.0, 0.0]);
    settle_ticks(&mut rt);
    let top_bar = element(&rt, "phone-back").rect;
    assert!(top_bar[1] >= 52.0, "under the status bar: {top_bar:?}");
    let room = element(&rt, "phone-room");
    assert!(room.fill.a > 0.0, "the bars' room takes the phone's ground");
    let screen = element(&rt, "phone-screen").rect;
    assert!(
        screen[1] + screen[3] <= 852.0 - 24.0 + 0.5,
        "over the nav bar: {screen:?}"
    );
}

/// Android's font size (Settings › Display › Font size) reaches the chrome
/// as iOS Dynamic Type does: 130% picks the nearest text size, and the
/// chrome's type grows with it. The iOS host keeps reporting its own
/// category instead.
#[test]
fn the_systems_font_size_sizes_the_chrome() -> Result<(), String> {
    let (_, mut rt) = rune_hosted();
    let before = rt.state.type_scale();
    rt.set_system_text_scale(1.3);
    settle_ticks(&mut rt);
    serve(&mut rt);
    if rt.state.content_size() != crate::desk::accessibility::ContentSize::ExtraExtraExtraLarge {
        return Err(format!(
            "130% is the nearest size: {:?}",
            rt.state.content_size()
        ));
    }
    let after = rt.state.type_scale();
    if after <= before {
        return Err(format!("the chrome's type grows: {before} -> {after}"));
    }

    let (_, mut ios) = detailed();
    hosted_by(&mut ios, HostKind::Native);
    ios.set_system_text_scale(1.3);
    settle_ticks(&mut ios);
    serve(&mut ios);
    if ios.state.content_size() != crate::desk::accessibility::ContentSize::Large {
        return Err("the iOS host reports its own category".to_owned());
    }
    Ok(())
}
