//! Pair a phone, as Settings and onboarding's last step show it: the QR and
//! link, how long the code lasts, which network the phone uses, and the
//! devices that can connect.

use super::tokens::layout::PAIR as GEOMETRY;
use crate::ui::tokens::Voice;
use rune::{El, TextStyle, col, el, row, text};
use rune_kit::ButtonVariant;

use super::settings::{primary, secondary};
use super::tokens::{Paint, Tokens};
use super::{Cover, Level, ListRow, Rhythm, Size, delay, empty_state, form_type, heading, icons};
use crate::desk::Desk;
use crate::pair::{self, Code, countdown, last_seen, needs_enable, no_address, trouble};

pub(super) const DETAIL: &str =
    "Scan a code with the phux app to reach this computer's sessions from your phone.";

/// What turning remote access on means, said before the button that does it.
const ENABLE: &str = "Phones can't connect to this computer yet. Allowing it turns on paired \
     mode: only devices you pair can connect, on your tailnet address, and nothing is opened \
     to your local network or the internet. The server restarts; your sessions keep running.";

/// No tailnet here, so no address a phone can reach. Nothing was changed.
const NO_ADDRESS: &str = "Phones reach this computer over Tailscale, and it isn't on a tailnet \
     yet. Install Tailscale here and on your phone, and sign in to the same account on both. \
     The code appears when you come back.";

/// The other way, said before the button that takes it.
const DIRECT: &str = "Or pair without Tailscale: the phone finds this computer by its key \
     from any network, directly or through a public relay that can't read the traffic. Only \
     devices you pair can connect. The server restarts; your sessions keep running.";

/// A button at the touch target: `Submit` for the step's one primary
/// action, `Outline` for the rest.
fn button(key: &'static str, label: &'static str, accent: bool, t: &Tokens) -> El {
    let variant = if accent {
        ButtonVariant::Submit
    } else {
        ButtonVariant::Outline
    };
    super::button(key, label, variant, Size::LARGE.touch(true), t).self_start()
}

/// A row title: the primary copy at the label weight.
fn title(t: &Tokens) -> TextStyle {
    primary(t).medium()
}

fn words(words: impl Into<String>, t: &Tokens) -> El {
    text(words.into())
        .font(secondary(t))
        .color(t.roles.text.dim.paint())
        .wrap()
}

/// The plate a code is drawn on: white by requirement, so any camera reads
/// it in either mode.
fn plate(key: &'static str, t: &Tokens) -> El {
    el().key(key)
        .size(GEOMETRY.qr, GEOMETRY.qr)
        .radius(t.radius.sm)
        .clip_rounded(t.radius.sm)
        .fill(rune::Color::WHITE)
        .border(t.space.hairline, t.roles.border.base.paint())
}

/// Words on the plate, in the ink a white plate takes in either mode.
fn plate_words(words: &'static str, t: &Tokens) -> El {
    text(words)
        .font(t.ty.caption)
        .color(rune::Color::BLACK)
        .a11y_hidden()
}

/// The code on its plate. Its picture fades in as each new code arrives;
/// while the next one is made the last stays, veiled, under a spinner
/// once that takes long enough to notice.
fn qr(desk: &Desk, code: &Code, t: &Tokens) -> El {
    let pairing = &desk.settings_ui.pairing;
    let frame = plate("pair-qr", t).role("image").label("Pairing QR code");
    let frame = match &pairing.qr {
        Some(image) => frame.child(delay::fade_in(
            el().key(format!("pair-qr-{}", code.credential))
                .cover()
                .pixels(image.pixels()),
            t,
        )),
        None => frame
            .center()
            .child(plate_words("Copy the link instead", t)),
    };
    if !pairing.minting {
        return frame;
    }
    let waits = &desk.waits;
    frame.child(delay::veil("pair-qr-veil", waits, t)).child(
        el().cover()
            .center()
            .child(delay::spinner("pair-qr-spinner", t.icon.size.lg, waits, t)),
    )
}

/// No code to keep while one is made: its plate, at the size the code
/// will have, saying so once that takes long enough to notice.
fn making(desk: &Desk, t: &Tokens) -> El {
    let words = plate_words("Making a code…", t).key("pair-minting-words");
    let caption = delay::shown(words, &desk.waits, t);
    row().w_full().child(
        plate("pair-minting", t)
            .center()
            .role("status")
            .label("Making a code")
            .child(caption),
    )
}

/// The code and what to do with it, or how to get one. A code being made
/// takes the place the code will have, so nothing under it moves.
fn code(desk: &Desk, t: &Tokens) -> El {
    let s = &t.space;
    let pairing = &desk.settings_ui.pairing;
    if let Some(locked) = &pairing.locked {
        return words(locked.clone(), t).key("pair-locked");
    }
    match &pairing.code {
        Some(Ok(code)) if pairing.minting && pairing.live_code(pair::now()).is_some() => {
            shown(desk, code, t)
        }
        _ if pairing.minting => making(desk, t),
        None => button("pair-show", "Show code", false, t).on_press(Desk::new_pair_code),
        Some(Err(error)) if needs_enable(error) => {
            col().w_full().gap(s.s3).child(words(ENABLE, t)).child(
                button("pair-allow", "Allow phones to connect", true, t)
                    .on_press(Desk::allow_phones),
            )
        }
        Some(Err(error)) if no_address(error) => col()
            .w_full()
            .gap(s.s3)
            .child(words(NO_ADDRESS, t).key("pair-no-address"))
            .child(
                row()
                    .w_full()
                    .gap(s.s2)
                    .flex_wrap()
                    .child(
                        button("pair-tailscale", "Get Tailscale", true, t)
                            .on_press(|d: &mut Desk, tx: &mut rune::Tx| d.get_tailscale(tx)),
                    )
                    .child(
                        button("pair-recheck", "Check again", false, t)
                            .on_press(Desk::new_pair_code),
                    ),
            )
            .child(words(DIRECT, t).key("pair-direct-words"))
            .child(
                button("pair-direct", "Pair without Tailscale", false, t)
                    .on_press(Desk::pair_directly),
            ),
        Some(Err(error)) => failed(error, pairing.copied, t),
        Some(Ok(code)) => shown(desk, code, t),
    }
}

/// Why no code came, with a retry and the details to copy.
fn failed(error: &str, copied: bool, t: &Tokens) -> El {
    let s = &t.space;
    let details = if copied { "Copied" } else { "Copy details" };
    col()
        .w_full()
        .gap(s.s3)
        .child(words(trouble(error), t).key("pair-error"))
        .child(
            row()
                .w_full()
                .gap(s.s2)
                .flex_wrap()
                .child(button("pair-retry", "Try again", false, t).on_press(Desk::new_pair_code))
                .child(
                    button("pair-details", details, false, t)
                        .on_press(|d: &mut Desk, tx: &mut rune::Tx| d.copy_pair_details(tx)),
                ),
        )
}

/// A live code: its QR while it lasts, how long it lasts, and its buttons.
fn shown(desk: &Desk, code: &Code, t: &Tokens) -> El {
    let s = &t.space;
    let pairing = &desk.settings_ui.pairing;
    let now = pair::now();
    let left = code.expires_at.map(|at| countdown(at - now));
    let expired = matches!(left, Some(None));
    let status = match left {
        Some(Some(left)) if code.once => format!("Expires in {left}. Works once."),
        Some(Some(left)) => format!("Expires in {left}."),
        Some(None) => "This code expired.".to_owned(),
        None => "Works until you make a new one or revoke it.".to_owned(),
    };
    let mut buttons = row().w_full().gap(s.s2).flex_wrap();
    if !expired {
        let copy = if pairing.copied {
            "Copied"
        } else {
            "Copy link"
        };
        buttons = buttons.child(
            button("pair-copy", copy, false, t)
                .on_press(|d: &mut Desk, tx: &mut rune::Tx| d.copy_pair_link(tx)),
        );
    }
    buttons =
        buttons.child(button("pair-new", "New code", expired, t).on_press(Desk::new_pair_code));
    let side = col()
        .grow(1.0)
        .min_w(GEOMETRY.side_min)
        .gap(s.s2)
        .child(
            text(status)
                .key("pair-expiry")
                .font(title(t))
                .color(t.roles.text.text.paint())
                .wrap(),
        )
        .child(words(code.network.words(), t).key("pair-network"))
        .child(words(
            "The link and code are secrets: share them only with your own phone.",
            t,
        ))
        .child(buttons);
    row()
        .w_full()
        .gap(s.s4)
        .flex_wrap()
        .items_start()
        .children((!expired).then(|| qr(desk, code, t)))
        .child(side)
}

fn devices(desk: &Desk, t: &Tokens) -> Option<El> {
    let s = &t.space;
    let listed = desk.settings_ui.pairing.devices.as_ref()?;
    let phone = t.touch();
    let mut list = col().key("pair-devices").w_full().gap(s.s1).child(heading(
        Level::Group,
        "Paired devices",
        phone,
        t,
    ));
    let now = pair::now();
    let devices: Vec<_> = match listed {
        Err(_) => {
            return Some(list.child(words("Couldn't list the paired devices.", t)));
        }
        // An older CLI lists the code on screen too, until a phone uses it.
        Ok(devices) => devices
            .iter()
            .filter(|d| {
                let shown = desk.settings_ui.pairing.live_code(now);
                d.last_seen.is_some() || shown.is_none_or(|code| code.credential != d.id)
            })
            .collect(),
    };
    if devices.is_empty() {
        let ty = form_type(phone, t);
        return Some(list.child(empty_state(
            Some(&icons::MACHINES),
            "No devices yet.",
            None,
            &ty,
            t,
        )));
    }
    for (at, device) in devices.into_iter().enumerate() {
        let id = device.id.clone();
        let name = device.name();
        let seen = last_seen(device.last_seen, now);
        let revoke = button("pair-revoke", "Revoke", false, t)
            .key(format!("pair-revoke-{at}"))
            .label(format!("Revoke {name}"))
            .on_press(move |d: &mut Desk| d.revoke_device(id.clone()));
        list = list.child(
            ListRow::new(format!("pair-device-{at}"), name, Rhythm::form(phone))
                .flush()
                .detail(seen.clone(), t)
                .description(seen)
                .trailing(revoke)
                .build(t),
        );
    }
    Some(list.child(words(
        "Revoking a device stops it connecting again; it can pair again with a new code.",
        t,
    )))
}

/// The whole panel. Onboarding leaves the device list to Settings.
pub(super) fn panel(desk: &Desk, t: &Tokens, with_devices: bool) -> El {
    let s = &t.space;
    col()
        .key("pair-phone")
        .w_full()
        .padding(s.s4)
        .gap(s.s3)
        .child(
            col()
                .w_full()
                .gap(s.s0_5)
                .child(heading(Level::Group, "Pair a phone", t.touch(), t))
                .child(words(DETAIL, t)),
        )
        .child(code(desk, t))
        .children(with_devices.then(|| devices(desk, t)).flatten())
}

#[cfg(test)]
mod tests;
