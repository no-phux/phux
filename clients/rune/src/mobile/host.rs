//! What a native host does for the runtime it embeds: it owns the
//! pasteboard, the link opener, haptics and the screen outside the surface.

use crate::num;
use serde_json::{Value, json};

use super::State;

pub fn set_active(rt: &mut rune::Runtime<State>, active: bool) {
    rt.finish_composition();
    rt.update(|state, tx| {
        state.connection.preedit = None;
        let now = std::time::SystemTime::now();
        let (away, returned) = state.native.as_mut().map_or((None, false), |native| {
            let returned = active && std::mem::take(&mut native.returned);
            (native.set_active(active, now), returned)
        });
        state.native_focus_changed(active, tx);
        if active {
            if !returned {
                state.resume_link(away);
            }
        } else {
            // A finger still down will not be heard lifting.
            state.phone_interrupted();
            state.flush_closed_tabs();
            state.send_held_answer();
            state.publish_native_focus_loss();
        }
        tx.instant();
    });
    before_frame(rt);
}

/// The app is coming back from the background. Start the link back now,
/// while the system animates the app in, rather than once it is active.
pub fn foreground(rt: &mut rune::Runtime<State>) {
    rt.update(|state, _| {
        let Some(native) = state.native.as_mut() else {
            return;
        };
        let away = native.foreground(std::time::SystemTime::now());
        state.resume_link(away);
    });
}

/// Retired host touches must leave Rune before a frame can fire their
/// long-press timer against a reopened page. Call before `LayerHost::frame`.
pub fn before_frame(rt: &mut rune::Runtime<State>) {
    let clock = rt.clock;
    crate::desk::phone::dismiss::flush_cancelled(rt, clock);
}

/// One of the host's touches. A page a swipe can take away sees it first,
/// as a system gesture recogniser does; everything else is Rune's
/// (`desk/phone/dismiss.rs`).
pub fn touch(
    rt: &mut rune::Runtime<State>,
    id: u64,
    phase: rune::TouchPhase,
    x: f32,
    y: f32,
    seconds: f64,
) {
    // A drag timed by its touch's own stamp, not by when a frame ran.
    if let Some(phone) = rt.state.phone.as_mut() {
        phone.stamps.record([x, y], seconds);
    }
    crate::desk::phone::dismiss::touch(rt, id, phase, x, y, seconds);
}

/// Whether the phone needs a frame every vsync now: a finger moving the
/// terminal or a coast it threw. The host keeps its display link running
/// while this holds, beside Rune's own animations.
pub fn wants_frames(rt: &rune::Runtime<State>) -> bool {
    rt.state.phone_driving_frames()
}

/// Called before a changed native viewport reaches Rune. Restart the grid's
/// wait before poll can send an old proposal ahead of the new layout.
pub fn viewport_changed(rt: &mut rune::Runtime<State>) {
    rt.update(|state, _| state.phone_viewport_changed());
}

/// What the last frame asked of the system.
///
/// An embedded runtime reaches no pasteboard, link opener or haptics; the
/// host that owns them answers. `haptics` lists every haptic asked for
/// since the last frame, oldest first, by its generator's name.
/// Every copy here is plain: this app writes no secret to the clipboard.
pub fn take_requests(rt: &mut rune::Runtime<State>) -> Value {
    let menu = crate::desk::phone::navigation::native::export(rt);
    let menu_request = crate::desk::phone::navigation::native::current(&mut rt.state);
    let copied = rt.copy_request.take();
    let copied = copied.as_ref().map(|write| write.content().text());
    let urls = rt.take_url_requests();
    let haptics = rt.take_haptics().into_iter();
    let haptics: Vec<_> = haptics.map(crate::desk::phone::haptics::name).collect();
    let state = &mut rt.state;
    let presence = state.take_presence();
    let attached = state.connection.status == phux_client_runtime::control::Status::Attached;
    let native = state.native.as_mut();
    let (connection, paste, attach, attaching, in_app, paste_menu) =
        native.map_or((false, false, false, None, Vec::new(), None), |native| {
            let attaching = native.attaching.front().map(|asked| asked.id);
            (
                std::mem::take(&mut native.connection_requested),
                std::mem::take(&mut native.paste_requested),
                std::mem::take(&mut native.attach_requested),
                attaching,
                std::mem::take(&mut native.in_app_urls),
                native.paste_menu.take(),
            )
        });
    // Where the menu opens from: the paperclip, or a hardware key's nowhere.
    let attach = attach.then(|| {
        rt.presented("phone-attach")
            .map_or([0.0; 4], |(rect, _)| rect)
    });
    // `attaching` names the pane a menu's picks or a pasted image answer.
    let attaching = attaching.filter(|_| paste || attach.is_some());
    json!({"connection": connection, "paste": paste, "attach": attach,
        "attaching": attaching, "copied_text": copied, "menu": menu, "menu_request": menu_request,
        "open_urls": urls, "open_in_app": in_app, "haptics": haptics, "presence": presence,
        "attached": attached, "paste_menu": paste_menu})
}

/// A pointer's secondary click at (`x`, `y`) in view points: over the
/// shown terminal it offers Paste there, in the next frame's `paste_menu`.
/// False anywhere else, where the click stays the touch it was.
pub fn secondary_click(rt: &mut rune::Runtime<State>, x: f32, y: f32) -> bool {
    let over = rt
        .presented("phone-stage")
        .is_some_and(|([left, top, w, h], _)| {
            (left..left + w).contains(&x) && (top..top + h).contains(&y)
        });
    let state = &mut rt.state;
    if !over || state.phone_page().is_some() || state.modal().is_some() {
        return false;
    }
    if state.shown_resource().is_none() {
        return false;
    }
    let Some(native) = state.native.as_mut() else {
        return false;
    };
    native.paste_menu = Some([x, y]);
    true
}

/// A trackpad's or wheel's scroll, by `delta` points since the last one, at
/// `at` in view points: what is under the pointer scrolls, as on a Mac.
pub fn scroll(
    rt: &mut rune::Runtime<State>,
    phase: rune::GesturePhase,
    delta: [f32; 2],
    at: [f32; 2],
) {
    rt.wheel_event(
        rune::WheelEvent::new(delta[0], delta[1])
            .at(at[0], at[1])
            .phase(phase)
            .precise(true),
    );
}

/// Whether a hardware keyboard is attached: its keys stand in for the key
/// bar, which gives its rows back to the terminal.
pub fn set_hardware_keyboard(rt: &mut rune::Runtime<State>, attached: bool) {
    rt.update_if(|state, tx| {
        let Some(native) = state.native.as_mut() else {
            return false;
        };
        let changed = native.hardware_keyboard != attached;
        native.hardware_keyboard = attached;
        if changed {
            tx.instant();
        }
        changed
    });
}

/// A tap on the phone's card, widget or Dynamic Island.
///
/// `phux://inbox`, or a pane to show once the computer's sessions are known.
/// The host holds it until attached. False for any other link, which is the
/// host's to handle.
pub fn open_link(rt: &mut rune::Runtime<State>, url: &str) -> bool {
    use crate::desk::presence::INBOX;
    use crate::desk::reveal::{Link, target};
    let inbox = url.trim_end_matches('/') == INBOX;
    if !inbox && !matches!(target(url), Some(Ok(Link::Pane(_)))) {
        return false;
    }
    rt.update(|state, tx| {
        if !inbox {
            state.close_inbox();
            state.open_system_link(url);
        } else if !state.inbox.open {
            state.close_phone_navigation();
            state.toggle_inbox();
        }
        tx.instant();
    });
    true
}

/// Words the host heard for `session` (the Action Button's dictation):
/// sent to that session's terminal once it shows, and never elsewhere.
pub fn dictate(rt: &mut rune::Runtime<State>, session: &str, text: &str) {
    rt.update(|state, tx| {
        state.dictate(session, text);
        tx.instant();
    });
}

/// Talk to Phux's words, as the sheet's JSON (`Talk`): a new agent, or
/// dictation to a session. Unreadable JSON is a bridge bug, said aloud.
pub fn talk(rt: &mut rune::Runtime<State>, request: &str) {
    rt.update(|state, tx| {
        state.talk_json(request);
        tx.instant();
    });
}

/// Talk to Phux's menus: hosts, their folders and the sessions, as JSON.
pub fn talk_menu(rt: &rune::Runtime<State>) -> serde_json::Value {
    rt.state.talk_menu()
}

/// Make `host` where Talk to Phux starts agents.
pub fn set_talk_host(rt: &mut rune::Runtime<State>, host: &str) {
    rt.update(|state, _| state.set_talk_host(host));
}

/// Where the phone's Live Activity gateway takes agent counts for it, and
/// its grant there; written to every computer it attaches to.
pub fn set_live(rt: &mut rune::Runtime<State>, device: &str, gateway: &str, grant: &str) {
    rt.update(|state, _| {
        if let Some(native) = state.native.as_mut() {
            let live =
                crate::desk::presence::Live::new(device.into(), gateway.into(), grant.into());
            native.live = Some(live);
        }
    });
}

/// The host's pasteboard text, answering a `paste` request. `None`: it
/// held more than the bridge carries, which is said rather than dropped.
pub fn paste(rt: &mut rune::Runtime<State>, text: Option<&str>) {
    rt.update(|state, tx| {
        match text {
            Some(text) => state.paste_from_host(text),
            None => state.paste_too_large(),
        }
        tx.instant();
    });
}

/// One file for the attachment request `id`, or `None` when the host
/// couldn't read it.
pub fn attach(rt: &mut rune::Runtime<State>, id: u64, extension: &str, data: Option<Vec<u8>>) {
    rt.update(|state, tx| {
        state.attach_from_host(id, extension, data);
        tx.instant();
    });
}

/// The host saw the network path change (Wi-Fi to cellular, a VPN coming
/// up): move the connection to it and probe, instead of waiting out the
/// quiet clock on a socket that may be dead.
pub fn path_changed(rt: &mut rune::Runtime<State>) {
    rt.update(|state, _| state.resume_link(None));
}

/// The system's accessibility settings Rune has no API for:
/// Reduce Transparency, Bold Text and the text size, as a
/// `UIContentSizeCategory` raw value. The phone's tokens read them; a
/// change draws a frame.
pub fn set_accessibility(
    rt: &mut rune::Runtime<State>,
    reduce_transparency: bool,
    bold_text: bool,
    content_size: &str,
) {
    rt.update_if(|state, tx| {
        let changed = state.set_accessibility(reduce_transparency, content_size)
            | state.set_bold_text(bold_text);
        if changed {
            tx.instant();
        }
        changed
    });
}

/// Report the platform display's maximum refresh rate in Hz (e.g. 120 Hz on
/// `ProMotion` iPhones) so OpenCode streaming text paces at native cadence.
pub fn set_display_hz(hz: f64) {
    crate::features::set_display_hz(hz);
}

/// Whether `VoiceOver` or Switch Control reads the phone: the terminal's
/// screen is built as words only then (`grid::Reader`).
pub fn set_assistive(rt: &mut rune::Runtime<State>, on: bool) {
    rt.update_if(|state, _| state.set_assistive_reader(on));
}

/// The host's pinch, `scale` since it began at (`x`, `y`): the terminal
/// follows it live, and the text size steps once as it ends.
pub fn pinch(rt: &mut rune::Runtime<State>, phase: rune::TouchPhase, scale: f32, x: f32, y: f32) {
    // Scaled about the canvas's centre as it was when the fingers landed.
    let centre = rt
        .presented("phone-canvas")
        .map_or([x, y], |([cx, cy, w, h], _)| [cx + w / 2.0, cy + h / 2.0]);
    rt.update_if(|state, tx| state.phone_pinch(phase, scale, [x, y], centre, tx));
}

/// The system keyboard's overlap of the surface, settled and drawn.
///
/// `target` is where it settles, `presented` where it is drawn this frame.
/// The layout takes the settled edge at once; the key bar, composer and
/// notices are drawn on the keyboard's real edge each frame.
pub fn keyboard(rt: &mut rune::Runtime<State>, target: f32, presented: f32) {
    rt.update_if(|state, tx| {
        let inset = |state: &State| state.phone.as_ref().map(|phone| phone.ride.inset());
        let before = inset(state);
        if !state.phone_keyboard(target, presented) {
            return false;
        }
        if inset(state) == before {
            // Landed under the screen: the bar it rode down on fades out.
            tx.animated();
        } else {
            // The terminal takes its final size at once, to refit once.
            tx.instant();
        }
        true
    });
}

/// The surface's edge colour as sRGB, so `UIKit` can paint the status-bar and
/// home-indicator strips it keeps outside the surface as one ground.
pub fn edge_srgb(rt: &rune::Runtime<State>) -> [f32; 3] {
    srgb(crate::ui::phone_edge_color(&rt.state))
}

/// The floating controls `UIKit` draws as Liquid Glass this frame.
///
/// Where the frame drew them (view points) and how opaque: `[]` off the
/// native host or where glass may not draw. A control something else covers (a sheet,
/// a page, a menu) is left out, so its glass never floats over a modal or
/// takes a tap meant for it.
pub fn controls(rt: &rune::Runtime<State>) -> Value {
    let Some(native) = rt.state.native.as_ref() else {
        return json!([]);
    };
    let controls = native.controls.borrow();
    let shown = controls.iter().filter_map(|control| {
        let ([x, y, w, h], opacity) = rt.presented(&control.key)?;
        let (cx, cy) = (x + w / 2.0, y + h / 2.0);
        let centre = rt.element_at(cx, cy)?;
        // Painted controls include a Rune label or icon. Those children
        // can be topmost; a competing sheet still wins the global pick.
        let uncovered = if control.painted {
            rt.element_at_in(&control.key, cx, cy).as_ref() == Some(&centre)
        } else {
            centre.key() == Some(control.key.as_str())
        };
        (uncovered && opacity > 0.01 && w >= 1.0 && h >= 1.0).then(|| {
            json!({"id": control.key, "rect": [x, y, w, h], "opacity": opacity,
                "label": control.label, "title": control.title, "symbol": control.symbol,
                "subtitle": control.subtitle.as_ref().map(|(text, _)| text),
                "subtitle_ink": control.subtitle.as_ref().map(|(_, ink)| srgb(*ink)),
                "leading": control.leading,
                "enabled": control.enabled, "dark": control.dark, "ink": srgb(control.ink),
                "badge": control.badge.map(srgb), "painted": control.painted,
                "square": rt.state.settings.square_phone_corners})
        })
    });
    // Reading order, so VoiceOver meets them as the eye does.
    let mut shown: Vec<Value> = shown.collect();
    // A row's controls share a centre line whatever their heights.
    shown.sort_by_key(|c| {
        let r = |i: usize| c["rect"][i].as_f64().unwrap_or_default();
        (
            num::sat_i64((r(1) + r(3) / 2.0).round()),
            num::sat_i64(r(0).round()),
        )
    });
    Value::Array(shown)
}

/// Queue the native control's accessibility press for the next frame.
/// Covered, inert or unknown controls queue nothing. True is queue acceptance,
/// not handler execution or delivery.
pub fn press(rt: &mut rune::Runtime<State>, key: &str) -> bool {
    let known = rt
        .state
        .native
        .as_ref()
        .is_some_and(|native| native.controls.borrow().iter().any(|c| c.key == key));
    known && rt.accessibility_action(key, rune::a11y::Action::Click, None)
}

/// A linear colour as sRGB, for `UIKit`.
fn srgb(color: rune::Color) -> [f32; 3] {
    [color.r, color.g, color.b].map(|linear| {
        let linear = linear.clamp(0.0, 1.0);
        if linear <= 0.003_130_8 {
            linear * 12.92
        } else {
            1.055 * linear.powf(1.0 / 2.4) - 0.055
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runtime() -> rune::Runtime<State> {
        let target = phux_client_runtime::Target::uds("/tmp/not-used");
        crate::test_support::runtime(
            super::super::with_target(target, None),
            crate::ui::view,
            (393.0, 852.0),
            rune::Env::new(true, 2.0),
        )
    }

    #[test]
    fn edge_colour_is_the_settings_page_or_the_terminal_ground_as_srgb() {
        crate::test_support::isolated_preferences(
            "mobile::host::tests::edge_colour_is_the_settings_page_or_the_terminal_ground_as_srgb",
            || {
                let mut rt = runtime();
                // No terminal yet: the theme's own ground, encoded for UIKit.
                let ground = edge_srgb(&rt);
                let linear = crate::ui::phone_edge_color(&rt.state);
                assert!(ground.iter().all(|c| (0.0..=1.0).contains(c)), "{ground:?}");
                let lifted = ground.iter().zip([linear.r, linear.g, linear.b]);
                assert!(
                    lifted.into_iter().all(|(srgb, linear)| *srgb >= linear),
                    "sRGB encoding never darkens a linear value"
                );
                rt.update(|state, _| state.settings_open = true);
                assert_ne!(edge_srgb(&rt), ground, "Settings paints its own page");
            },
        );
    }

    #[test]
    fn a_tapped_card_opens_the_inbox_or_its_pane_and_nothing_else() {
        let mut rt = runtime();
        assert!(open_link(&mut rt, "phux://inbox"));
        assert!(open_link(&mut rt, "phux://inbox/"), "open already");
        assert!(rt.state.inbox.open);
        assert!(open_link(&mut rt, "phux://pane/@3"));
        assert!(!rt.state.inbox.open);
        for other in [
            "phux://connect?quic=quic://mini:8788",
            "phux://folder/tmp",
            "phux://session/work",
            "phux://pane/3",
        ] {
            assert!(!open_link(&mut rt, other), "{other}");
        }
    }

    #[test]
    fn a_frames_requests_are_taken_once_and_copies_leave_as_plain_text() {
        crate::test_support::isolated_preferences(
            "mobile::host::tests::a_frames_requests_are_taken_once_and_copies_leave_as_plain_text",
            || {
                let mut rt = runtime();
                let quiet = json!({"connection": false, "paste": false, "attach": null,
            "attaching": null, "copied_text": null, "menu": null, "menu_request": null,
            "open_urls": [], "open_in_app": [], "haptics": [], "presence": null,
            "attached": false, "paste_menu": null});
                assert_eq!(take_requests(&mut rt), quiet);
                rt.update(|state, tx| {
                    state.toggle_machines();
                    tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Medium));
                    tx.haptic(rune::Haptic::Selection);
                    tx.copy("selected words".to_owned());
                    let native = state.native.as_mut().unwrap();
                    native.paste_requested = true;
                    native.in_app_urls.push("http://localhost:5173/".to_owned());
                });
                assert_eq!(
                    take_requests(&mut rt),
                    json!({"connection": true, "paste": true, "attach": null,
                "attaching": null, "copied_text": "selected words", "menu": null, "menu_request": null,
                "open_urls": [], "open_in_app": ["http://localhost:5173/"],
                "haptics": ["medium", "selection"],
                "presence": null,
                "attached": false, "paste_menu": null})
                );
                assert_eq!(take_requests(&mut rt), quiet, "each request is served once");
            },
        );
    }
}
