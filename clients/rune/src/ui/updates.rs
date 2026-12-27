//! Updates on screen: a card in the notification stack that never takes
//! the keyboard by itself, the status-line pill that reopens it, and the
//! section in settings.

mod phux;

#[cfg(test)]
mod checking_tests;

use super::overlay::notice_card;
use crate::ui::tokens::Voice;
use rune::{El, TextStyle, col, row, text};
use rune_kit::{ButtonVariant, Progress};

use super::settings::{Toggle, primary, secondary, toggle};
use super::tokens::{MONO, Paint, Tokens};
use super::{Button, Level, Size, button, delay, heading};
use crate::desk::Desk;
use crate::desk::updates::{Action, PREVIEW_2, Updater, Work};
use crate::updates::VERSION;

/// The update's one primary action, a kit `Submit` button in the Tab
/// order.
fn act_button(action: Action, key: &'static str, size: Size, t: &Tokens) -> El {
    button(key, action.label(), ButtonVariant::Submit, size, t)
        .on_press(|d: &mut Desk, tx: &mut rune::Tx| d.update_act(tx))
}

/// The way past a server that will never be updated, while the app waits.
fn anyway_button(updater: &Updater, key: &'static str, size: Size, t: &Tokens) -> Option<El> {
    let waits = !updater.busy() && !updater.left_behind().is_empty();
    waits.then(|| {
        button(
            key,
            "Update the app anyway",
            ButtonVariant::Outline,
            size,
            t,
        )
        .on_press(|d: &mut Desk, tx: &mut rune::Tx| d.update_app_anyway(tx))
    })
}

/// Real transfer progress only; verifying has no percentage to show.
fn progress(percent: u8, t: &Tokens) -> El {
    Progress::new(Some(f32::from(percent) / 100.0))
        .build(t.controls(false))
        .key("update-progress")
        .label("Download progress")
}

/// What the updater says now. `in_place` is Settings' own line, whose
/// button says it is checking: the line keeps its last answer meanwhile.
/// The app version on its way: staged, else due.
fn incoming(updater: &Updater) -> Option<&String> {
    updater.staged.as_ref().or_else(|| {
        (updater.release.as_ref())
            .filter(|_| updater.app_due())
            .map(|release| &release.version)
    })
}

/// What is in the incoming app, from its release notes.
fn notes_button(updater: &Updater, t: &Tokens) -> Option<El> {
    let url = crate::updates::Release::notes_url(incoming(updater)?);
    let open = move |_: &mut Desk, tx: &mut rune::Tx| drop(tx.open_url(&url));
    Some(
        button(
            "update-notes",
            "What's new",
            ButtonVariant::Outline,
            Size::SMALL,
            t,
        )
        .on_press(open),
    )
}

fn headline(updater: &Updater, in_place: bool) -> String {
    match (updater.work, updater.action(), incoming(updater)) {
        (Work::Downloading(percent), ..) => format!("Downloading… {percent}%"),
        (Work::Verifying, ..) => "Verifying…".to_owned(),
        (Work::Server, ..) => "Updating phux and handing the server off…".to_owned(),
        (Work::Checking, ..) if !in_place => "Checking…".to_owned(),
        (_, Some(Action::UpdateServer { .. }), _) => "A phux update is ready".to_owned(),
        (_, None, _) if updater.only_waits() => "A phux update waits for a newer app".to_owned(),
        // Never "up to date" over an error: the lines below say what failed.
        (_, None, _) if updater.message.is_some() => "Couldn't check for updates".to_owned(),
        (_, None, Some(version)) if !updater.left_behind().is_empty() => {
            let servers = match updater.left_behind().len() {
                1 => "a server",
                _ => "your servers",
            };
            format!("Phux app {version} waits for {servers}")
        }
        (_, _, Some(version)) if updater.staged.is_some() => {
            format!("Phux app {version} installs on restart")
        }
        (_, _, Some(version)) => format!("Phux app {version} is available"),
        _ if updater.release.is_some() => "You're up to date".to_owned(),
        _ => "Not checked yet".to_owned(),
    }
}

/// What the update means for the sessions and the server. The window's own
/// machine may be `remote`, and phux here is always this computer's.
fn detail(updater: &Updater, remote: Option<&str>) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(machine) = remote.filter(|_| updater.phux_due()) {
        lines.push(format!(
            "This updates phux on this computer, not on {machine}."
        ));
    }
    if let Some(cli) = updater.cli.as_ref().filter(|cli| cli.available) {
        lines.push(match &cli.native_command {
            Some(command) if !cli.mutable => {
                format!(
                    "phux {} is out. Update it with: {command}",
                    cli.target_label
                )
            }
            _ => format!("phux {} → {}", cli.current, cli.target_label),
        });
    }
    if let Some((now, incoming)) = updater.protocol_warning() {
        lines.push(format!(
            "This changes the protocol from {now} to {incoming}; the server needs updating too."
        ));
    }
    let waits = updater.server_waits();
    let said = updater
        .message
        .clone()
        .filter(|said| Some(said) != waits.as_ref());
    lines.extend(updater.app_waits());
    lines.extend(waits);
    lines.extend(said);
    lines
}

fn lines(desk: &Desk, t: &Tokens, style: TextStyle) -> El {
    let remote = desk.machines.current.as_deref();
    let mut list = col().w_full().gap(t.space.s0_5);
    for line in detail(&desk.updater, remote) {
        list = list.child(
            text(line)
                .font(style)
                .color(t.roles.text.dim.paint())
                .wrap(),
        );
    }
    list
}

/// How to see beforehand what 2.0 would do with the sessions here, while the
/// next step takes them there. A command, so in the mono face.
fn preview(updater: &Updater, key: &'static str, style: TextStyle, t: &Tokens) -> Option<El> {
    if !updater.moves_here_to_2() {
        return None;
    }
    let line = text(PREVIEW_2)
        .font(style.family(MONO))
        .color(t.roles.text.text.paint())
        .wrap()
        .grow(1.0)
        .min_w(0.0);
    let copy = button(key, "Copy", ButtonVariant::Outline, Size::SMALL, t)
        .on_press(|_: &mut Desk, tx: &mut rune::Tx| tx.copy(PREVIEW_2.to_owned()));
    let why = "First see what 2.0 would do with your sessions. This installs nothing and changes \
               nothing:";
    Some(
        col()
            .w_full()
            .gap(t.space.s0_5)
            .child(text(why).font(style).color(t.roles.text.dim.paint()).wrap())
            .child(
                row()
                    .w_full()
                    .gap(t.space.s2)
                    .items_center()
                    .child(line)
                    .child(copy),
            ),
    )
}

/// The update, while it is due: a member of the notification stack
/// (`overlay::stack`), above any question and toast, that never takes the
/// keyboard by itself.
pub(super) fn card(desk: &Desk, p: &Tokens) -> Option<El> {
    let t = p;
    let updater = &desk.updater;
    if !updater.card_open() {
        return None;
    }
    let percent = match updater.work {
        Work::Downloading(percent) => Some(percent),
        _ => None,
    };
    let close = super::close_button(
        "update-dismiss",
        "Dismiss",
        super::CloseAt::Card,
        t,
        Desk::dismiss_update,
    );
    let headline = notice_card::title(headline(updater, false), t).wrap();
    let mut card = notice_card::Card::new("update-card", headline, close);
    // No empty row of detail to hold the action off its headline.
    if !detail(updater, desk.machines.current.as_deref()).is_empty() {
        card.body.push(lines(desk, t, t.ty.caption));
    }
    card.body
        .extend(preview(updater, "update-preview-copy", t.ty.caption, t));
    card.body
        .extend(percent.map(|percent| progress(percent, t).key("update-card-progress")));
    // The way around comes before the one primary action, at the corner.
    card.actions.extend(notes_button(updater, t));
    card.actions
        .extend(anyway_button(updater, "update-anyway", Size::SMALL, t));
    card.actions
        .extend((updater.action()).map(|action| act_button(action, "update-act", Size::SMALL, t)));
    Some(notice_card::card(card, false, false, t))
}

/// Check now, always in its place: held while any update work runs, and
/// while a check runs it says so, its spinner beside it once that takes
/// long enough to notice. It answers in Settings, never in the stack.
fn check_button(desk: &Desk, t: &Tokens) -> [El; 2] {
    let updater = &desk.updater;
    let checking = updater.work == Work::Checking;
    let label = if checking { "Checking…" } else { "Check now" };
    let held = updater.busy();
    let check = Button::new(
        "update-check",
        label,
        ButtonVariant::Outline,
        Size::LARGE.touch(true),
    )
    .disabled(held)
    .build(t);
    let check = if held {
        check
    } else {
        check.on_press(|d: &mut Desk| d.updater.check_in_place())
    };
    let size = t.icon.size.sm;
    let spinner = rune::el()
        .size(size, size)
        .self_center()
        .children(checking.then(|| delay::spinner("update-checking", size, &desk.waits, t)));
    [check, spinner]
}

/// The update in the titlebar, off the terminal: opens its card.
pub(super) fn pill(desk: &Desk, p: &Tokens) -> Option<El> {
    let t = p;
    let updater = &desk.updater;
    let label = match updater.work {
        Work::Idle | Work::Checking => updater.action().map(|_| "Update ready")?,
        _ => "Updating…",
    };
    (!updater.card_open()).then(|| {
        button("update-pill", label, ButtonVariant::Submit, Size::SMALL, t)
            .on_press(Desk::reopen_update)
            .radius(t.radius.full)
    })
}

/// What a person reports: the distributed app's own name and version, when
/// it has one, and the app core inside it.
fn version(desk: &Desk) -> String {
    let app = desk
        .native
        .as_ref()
        .and_then(|native| native.app.as_deref());
    app.map_or_else(
        || format!("Phux app {VERSION}"),
        |app| format!("{app} (app core {VERSION})"),
    )
}

/// What a person reports from the phone: the app, the device and its
/// system, and the computer with its phux. Copy version info copies them.
pub(crate) fn version_lines(desk: &Desk) -> Vec<String> {
    let native = desk.native.as_ref();
    let device = native.and_then(|n| n.device.clone());
    let server = (native.and_then(|n| n.server.as_ref()))
        .map(|(host, version)| format!("{host} · phux {version}"));
    [Some(version(desk)), device, server]
        .into_iter()
        .flatten()
        .collect()
}

/// The phone's About: its versions, a way to copy them, and What's new.
fn about(desk: &Desk, t: &Tokens) -> El {
    let s = &t.space;
    let lines = version_lines(desk);
    let copied = lines.join("\n");
    let words = lines.into_iter().enumerate().map(|(index, line)| {
        let (font, ink) = if index == 0 {
            (primary(t), t.roles.text.text.paint())
        } else {
            (secondary(t), t.roles.text.dim.paint())
        };
        text(line).font(font).color(ink).wrap()
    });
    let size = Size::LARGE.touch(true);
    let copy = button(
        "about-copy",
        "Copy version info",
        ButtonVariant::Outline,
        size,
        t,
    )
    .on_press(move |_: &mut Desk, tx: &mut rune::Tx| tx.copy(copied.clone()));
    let news = button("about-news", "What's new", ButtonVariant::Outline, size, t)
        .on_press(|d: &mut Desk, tx: &mut rune::Tx| d.phone_news(tx));
    col()
        .w_full()
        .gap(s.s2)
        .child(heading(Level::Group, "About", t.touch(), t))
        .children(words)
        .child(
            text("Updates come through TestFlight or the App Store.")
                .font(secondary(t))
                .color(t.roles.text.dim.paint())
                .wrap(),
        )
        .child(row().w_full().gap(s.s2).flex_wrap().child(copy).child(news))
}

pub(super) fn settings(desk: &Desk, t: &Tokens) -> El {
    let s = &t.space;
    let dim = t.roles.text.dim.paint();
    if desk.native.is_some() {
        return about(desk, t);
    }
    let updater = &desk.updater;
    let mut buttons = row().w_full().gap(s.s2).flex_wrap();
    if let Some(action) = updater.action() {
        let mut act = act_button(action, "update-act-settings", Size::LARGE.touch(true), t);
        if desk.phone.is_some() {
            act = act.w_full().min_w(0.0);
        }
        buttons = buttons.child(act);
    }
    let size = Size::LARGE.touch(true);
    buttons = buttons.children(anyway_button(updater, "update-anyway-settings", size, t));
    buttons = buttons.children(check_button(desk, t));
    let installed = updater
        .cli
        .as_ref()
        .map_or(String::new(), |cli| format!(" · phux {}", cli.current));
    let mut section = col()
        .w_full()
        .gap(s.s2)
        .child(heading(Level::Group, "Updates", t.touch(), t))
        .child(
            col()
                .w_full()
                .gap(s.s0_5)
                .child(
                    text(headline(updater, true))
                        .font(primary(t).medium())
                        .color(t.roles.text.text.paint())
                        .wrap(),
                )
                .child(
                    text(format!("Phux app {VERSION}{installed}"))
                        .font(secondary(t))
                        .color(dim)
                        .wrap(),
                ),
        )
        .child(lines(desk, t, secondary(t)))
        .children(preview(
            updater,
            "update-preview-copy-settings",
            secondary(t),
            t,
        ));
    if let Work::Downloading(percent) = updater.work {
        section = section.child(progress(percent, t));
    }
    if let Err(reason) = updater.install {
        return section.child(text(reason).font(secondary(t)).color(dim).wrap());
    }
    let automatic = Toggle {
        key: "set-update-auto",
        title: "Check automatically",
        detail: "At launch and every six hours. Nothing installs without a click.",
        on: updater.automatic,
        press: Desk::toggle_update_automatic,
        enabled: true,
    };
    section = section
        .child(buttons)
        // The section's card supplies the row gutter, on a phone and a
        // desk alike: the toggle lines up with the words above it.
        .child(toggle(automatic, t).px(0.0));
    section.child(phux::settings(desk, t))
}

/// Failures and compatibility warnings stay in view even when search hides
/// the About & Updates category. A status mark calls attention to plain
/// readable text; the surrounding Settings cards keep the same geometry.
pub(super) fn warnings(desk: &Desk, t: &Tokens) -> Option<El> {
    let s = &t.space;
    let updater = &desk.updater;
    let mut messages: Vec<_> = updater.message.iter().cloned().collect();
    if let Some((now, incoming)) = updater.protocol_warning() {
        messages.push(format!(
            "Protocol {now} → {incoming}. The server needs updating too."
        ));
    }
    if messages.is_empty() {
        return None;
    }
    Some(
        row()
            .key("settings-update-warning")
            .w_full()
            .padding(s.s4)
            .gap(s.s2)
            .items_start()
            .radius(t.radius.md)
            .fill(t.roles.wash.hover.paint())
            .role("alert")
            .label(messages.join(" "))
            .child(super::badge::mark(t, phux_design::State::Failed, t.icon.size.md).a11y_hidden())
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(s.s1)
                    .children(messages.into_iter().map(|message| {
                        text(message)
                            .font(secondary(t))
                            .color(t.roles.text.text.paint())
                            .wrap()
                            .a11y_hidden()
                    })),
            ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launch::Resolved;

    #[test]
    fn nothing_extra_is_said_with_no_server_update_due() {
        let desk = Desk::with_preferences(
            &Resolved::offline("not launched"),
            None,
            rune::prefs::Prefs::memory(),
        );
        assert!(detail(&desk.updater, Some("mini")).is_empty());
    }

    /// A held server update is no failed check, and not "up to date" either.
    #[test]
    fn a_held_server_update_has_its_own_heading() {
        let mut desk = Desk::with_preferences(
            &Resolved::offline("held update"),
            None,
            rune::prefs::Prefs::memory(),
        );
        desk.updater.hold_for_test("99.0");
        let held = "A phux update waits for a newer app";
        assert_eq!(headline(&desk.updater, false), held);
        // Asked for by hand, the same words come back as the answer, once.
        desk.updater.upgrade_server();
        assert_eq!(headline(&desk.updater, false), held);
        let said = detail(&desk.updater, None);
        let waits = said.iter().filter(|line| line.contains("newer app"));
        assert_eq!(waits.count(), 1, "{said:?}");
        // A check that failed still says so.
        desk.updater.message = Some("phux: offline".into());
        assert_eq!(headline(&desk.updater, false), "Couldn't check for updates");
    }

    /// An app that would leave a server behind offers one thing: going on.
    #[test]
    fn a_waiting_app_names_the_server_and_can_be_taken_anyway() {
        let mut desk = Desk::with_preferences(
            &Resolved::offline("waiting app"),
            None,
            rune::prefs::Prefs::memory(),
        );
        desk.updater.install = Ok("/not-an-installed-app".into());
        desk.updater.hold_for_test("1.0");
        desk.updater.cli = None;
        desk.updater.release = Some(crate::updates::Release {
            version: "999.0.0".into(),
            sha256: String::new(),
            size: 1,
            protocol: "999.0".into(),
        });
        let said = headline(&desk.updater, false);
        assert_eq!(said, "Phux app 999.0.0 waits for a server");
        let lines = detail(&desk.updater, None).join(" ");
        assert!(lines.contains("this computer"), "{lines}");
        let mut rt = crate::test_support::runtime(
            desk,
            crate::ui::view,
            (1100.0, 720.0),
            rune::Env::new(false, 1.0),
        );
        rt.frame(0.0);
        assert!(rt.find("update-act").is_none());
        assert!(crate::ui::element(&rt, "update-anyway").focusable);
    }

    /// Every pressable is focusable, the card's action included;
    /// opening the card never moves focus into it.
    #[test]
    fn main_window_update_card_joins_tab_order_without_taking_focus() {
        let mut desk = Desk::with_preferences(
            &Resolved::offline("update card focus"),
            None,
            rune::prefs::Prefs::memory(),
        );
        desk.updater.install = Ok("/not-an-installed-app".into());
        desk.updater.staged = Some("999.0.0".into());
        desk.updater.reopen();
        let mut rt = crate::test_support::runtime(
            desk,
            crate::ui::view,
            (1100.0, 720.0),
            rune::Env::new(false, 1.0),
        );
        rt.frame(0.0);
        let action = crate::ui::element(&rt, "update-act");
        assert!(action.focusable, "the card's action is a Tab stop");
        assert!(!action.focused, "the card never takes the keyboard");
        assert!(crate::ui::element(&rt, "update-dismiss").focusable);
        assert!(crate::ui::element(&rt, "update-notes").focusable);
    }
}
