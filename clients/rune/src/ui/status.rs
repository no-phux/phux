//! The window's words about itself: the status line, the bar an action
//! waits in, and what stands in for a terminal that isn't there.

use crate::ui::tokens::Voice;
use crate::ui::tokens::layout::STATUS;
use phux_client_core::other_major::{Older, older_side};
use phux_protocol::ids::ResourceId;
use rune::{El, col, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Progress};

use super::Tokens;

use super::tokens::MONO;
use super::{Paint, Size, badge, button, icons, keep_from_pane, tabs, tip};
use crate::desk::link::Standing;
use crate::desk::{Desk, Pending};
use crate::keys::Shortcut;
use crate::launch::{INSTALL, INSTALL_NEW_APP};

mod banner;
mod confirm;
mod dead_end;
mod phone;
mod titlebar;
mod wait;
pub(super) use banner::banner;
pub(super) use confirm::confirm_bar;
pub(in crate::ui) use confirm::question_bar;
#[cfg(test)]
#[cfg(test)]
use confirm::{Names, question};
pub(super) use titlebar::{hover_toolbar, tab_row, top};
#[cfg(test)]
mod chrome_gallery;

/// A button as this window's form is used: on a phone, big enough to touch.
fn touchable(button: El, t: &Tokens) -> El {
    button.min_h(t.touch_min()).min_w(t.touch_min())
}

/// The refusal says the server is the one behind.
fn server_behind(words: &str) -> bool {
    match older_side(words) {
        Older::Server(_) => true,
        Older::Client(_) => false,
        Older::Unknown => words.contains("update the phux server"),
    }
}

/// The server's sentence, where it says more than which side is behind.
fn more(words: &str) -> String {
    if older_side(words) == Older::Unknown {
        format!(" {words}")
    } else {
        String::new()
    }
}

/// The server speaks 2.0 or later, which no version of this app will.
fn app_is_over(standing: &Standing) -> bool {
    matches!(standing, Standing::Incompatible(words) if matches!(older_side(words), Older::Client(_)))
}

/// The way on from an app that phux has outgrown, and the way back.
fn over(machine: &str, remote: bool) -> (&'static str, String) {
    let there = if remote {
        format!(
            " on {machine}. Installing the new app also moves phux on this computer to the blood \
             channel"
        )
    } else {
        String::new()
    };
    let detail = format!(
        "This app is for phux 1.x. phux on {machine} is 2.0: use the new app.\n\
         To go back, run `phux channel stable`{there}."
    );
    ("Use the new Phux app", detail)
}

/// Whether this computer's updates can fix `standing`. The app can always
/// catch up, but a server behind on another machine updates there.
fn updates_can_fix(standing: &Standing, remote: bool) -> bool {
    match standing {
        Standing::Incompatible(words) => !(app_is_over(standing) || remote && server_behind(words)),
        _ => false,
    }
}
/// `machine` mid-sentence, where this computer's label reads lowercase.
fn mid_sentence(machine: &str) -> &str {
    if machine == crate::machines::LOCAL {
        crate::desk::link::here()
    } else {
        machine
    }
}

/// What stands in for the terminal: the words, then what can be done.
fn words(standing: &Standing, machine: &str, remote: bool) -> (&'static str, String) {
    let machine = mid_sentence(machine);
    match standing {
        Standing::Starting => ("Starting phux…", String::new()),
        Standing::Installing => (
            "Installing phux…",
            "Downloading and checking the latest release. This takes a minute.".to_owned(),
        ),
        Standing::NoCli(None) => (
            "phux isn't installed",
            "This app runs on the phux command-line tool. Install it here, or paste the line \
             below into Terminal; either way this window connects on its own."
                .to_owned(),
        ),
        Standing::NoCli(Some(why)) => (
            "phux didn't install",
            format!("The installer said: {why}. Check your connection and try again."),
        ),
        // The server says which side is behind.
        Standing::Incompatible(words) if server_behind(words) && remote => (
            "Update the phux server",
            format!(
                "This app is newer than the server on {machine}, and updating it happens there: \
                 run `phux update` on {machine}, then retry.{}",
                more(words)
            ),
        ),
        Standing::Incompatible(words) if server_behind(words) => (
            "Update the phux server",
            format!(
                "This app is newer than the server on {machine}.{}",
                more(words)
            ),
        ),
        Standing::Incompatible(_) if app_is_over(standing) => over(machine, remote),
        Standing::Incompatible(words) => (
            "Update Phux",
            format!(
                "The server on {machine} was upgraded past this app, so they can't talk. Your \
                 sessions are safe.{}",
                more(words)
            ),
        ),
        Standing::Unreachable(why) => ("Can't reach phux", why.clone()),
        Standing::Connecting(why) if why.is_empty() => (
            "Still connecting…",
            format!("Waiting for phux on {machine} to respond."),
        ),
        Standing::Connecting(why) => ("Still connecting…", why.clone()),
        Standing::Closed(why) if why.is_empty() => (
            "Disconnected",
            format!("The connection to {machine} ended. Retry to connect again."),
        ),
        Standing::Closed(why) => ("Disconnected", why.clone()),
        Standing::NoSessions => (
            "No sessions",
            format!("Nothing is running on {machine} yet."),
        ),
        Standing::NoTerminals => (
            "No tabs",
            "This session is empty. Open a tab in it.".to_owned(),
        ),
        Standing::Ended(1) => (
            "phux restarted",
            format!(
                "This session's pane stopped when phux restarted on {machine}. Restore starts it again."
            ),
        ),
        Standing::Ended(n) => (
            "phux restarted",
            format!(
                "This session's {n} panes stopped when phux restarted on {machine}. Restore starts them again."
            ),
        ),
        Standing::Restoring(1) => (
            "Restoring pane…",
            "The server restarted; this session's pane is starting again.".to_owned(),
        ),
        Standing::Restoring(n) => (
            "Restoring panes…",
            format!("The server restarted; this session's {n} panes are starting again."),
        ),
        Standing::Opening => ("Opening pane…", String::new()),
        Standing::OpeningStalled => (
            "This pane didn't load",
            format!("Its picture never arrived from {machine}. Try again to load it."),
        ),
    }
}

/// An indeterminate bar for a wait with no known end (kit `Progress`): a
/// segment sweeping a track on the render clock. Reduced motion holds it.
fn progress(label: &'static str, t: &Tokens) -> El {
    Progress::new(None)
        .build(t.controls(false))
        .key("placeholder-progress")
        .label(label)
        .w(STATUS.progress_w)
}

/// An install line, to copy: a command, so in the mono face.
fn install_line(command: &'static str, t: &Tokens) -> El {
    row()
        .max_w(STATUS.placeholder_w)
        .gap(t.space.s2)
        .items_center()
        .child(
            text(command)
                .font(t.ty.caption.family(MONO))
                .color(t.roles.text.text.paint())
                .wrap()
                .shrink()
                .min_w(0.0),
        )
        .child(
            Button::new("Copy")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Small)
                .on_press(|_: &mut Desk, tx: &mut rune::Tx| tx.copy(command.to_owned()))
                .build(&t.kit)
                .key("placeholder-copy"),
        )
}

/// Something the window offers to do about where it stands, before it is
/// drawn: a compact desktop button, or a phone's full-width one.
#[derive(Clone, Copy)]
struct Act {
    label: &'static str,
    key: &'static str,
    press: fn(&mut Desk),
    /// The remedy itself, not a way elsewhere.
    primary: bool,
}

impl Act {
    const fn new(label: &'static str, key: &'static str, press: fn(&mut Desk)) -> Self {
        Self {
            label,
            key,
            press,
            primary: true,
        }
    }

    const fn secondary(self) -> Self {
        Self {
            primary: false,
            ..self
        }
    }

    /// Give the first remedy visual priority on both surfaces.
    fn prioritized(acts: &[Self]) -> impl Iterator<Item = Self> + '_ {
        let primary = acts.iter().position(|act| act.primary);
        acts.iter().enumerate().map(move |(at, act)| Self {
            primary: Some(at) == primary,
            ..*act
        })
    }

    fn button(self, t: &Tokens) -> El {
        let variant = if self.primary {
            ButtonVariant::Submit
        } else {
            ButtonVariant::Outline
        };
        button(self.key, self.label, variant, Size::LARGE, t)
            .grow(0.0)
            .label(self.label)
            .on_press(self.press)
    }
}

/// The title and detail for `standing`, in this window's voice: the phone
/// app has its own for what a desktop would answer with a command.
fn said(desk: &Desk, standing: &Standing) -> (String, String) {
    let machine = desk.machines.label();
    let on_phone = desk
        .native
        .as_ref()
        .and_then(|_| phone::words(standing, machine, desk.unpaired(), desk.quiet_title()));
    on_phone.unwrap_or_else(|| {
        let (title, detail) = words(standing, machine, desk.machines.current.is_some());
        (title.to_owned(), detail)
    })
}

/// The one thing to do about `standing`, when there is one. `updates` is
/// whether this computer's can fix it.
fn remedy(standing: &Standing, updates: bool) -> Option<Act> {
    Some(match standing {
        Standing::Starting | Standing::Installing | Standing::Opening | Standing::Restoring(_) => {
            return None;
        }
        Standing::NoCli(None) => {
            Act::new("Install phux", "placeholder-install", Desk::install_phux)
        }
        Standing::NoCli(Some(_)) => {
            Act::new("Try again", "placeholder-install", Desk::install_phux)
        }
        Standing::NoSessions => Act::new("New session", "placeholder-session", Desk::new_session),
        Standing::OpeningStalled => refresh_streams(),
        Standing::NoTerminals => Act::new("New tab", "placeholder-terminal", Desk::new_tab),
        Standing::Ended(_) => Act::new("Restore", "placeholder-restore", Desk::restore_session),
        Standing::Incompatible(_) if updates => {
            Act::new("Check for updates", "placeholder-update", |d| {
                d.updater.check_now();
            })
        }
        Standing::Incompatible(_)
        | Standing::Unreachable(_)
        | Standing::Closed(_)
        | Standing::Connecting(_) => retry(),
    })
}

const fn retry() -> Act {
    Act::new("Retry", "placeholder-retry", Desk::reconnect)
}

const fn choose_terminal() -> Act {
    Act::new(
        "Choose pane…",
        "placeholder-choose-terminal",
        Desk::choose_terminal,
    )
}

const fn refresh_streams() -> Act {
    Act::new(
        "Try again",
        "placeholder-refresh",
        Desk::refresh_terminal_streams,
    )
}

fn stage_actions(desk: &Desk, standing: &Standing) -> Vec<Act> {
    let native = desk.native.is_some();
    // The phone app has no updater, and its other computers are in its host.
    let updates = !native && updates_can_fix(standing, desk.machines.current.is_some());
    // A native phone pairs with one computer at a time, as its palette says.
    let elsewhere = if native {
        "Change computer…"
    } else {
        "Other hosts…"
    };
    let repair = phone::repair(desk, standing, "placeholder-pair");
    let repairs = repair.is_some();
    repair
        .into_iter()
        .chain(remedy(standing, updates))
        .chain((*standing == Standing::OpeningStalled).then(|| choose_terminal().secondary()))
        .chain(desk.can_review_raw_relaunch().then(|| {
            Act::new(
                "Restart stopped pane…",
                "placeholder-review-raw",
                Desk::review_raw_relaunch,
            )
            .secondary()
        }))
        // A server updated from elsewhere never says so.
        .chain(updates.then(retry))
        // Pairing again already goes where the phone's computers are.
        .chain((!repairs).then(|| {
            Act::new(elsewhere, "placeholder-machines", Desk::toggle_machines).secondary()
        }))
        .collect()
}

/// What stands in for the terminal, and what can be done about it.
pub(super) fn placeholder(desk: &Desk, t: &Tokens) -> El {
    let standing = desk.standing();
    // A wait that ends on its own is the stage's (`stage_wait`).
    if crate::desk::link::waits(&standing) {
        return rune::el();
    }
    let (title, detail) = said(desk, &standing);
    let failed = matches!(
        standing,
        Standing::Unreachable(_) | Standing::Incompatible(_) | Standing::NoCli(Some(_))
    );
    let acts = stage_actions(desk, &standing);
    let extra = match standing {
        Standing::Installing => Some(progress("Installing phux", t)),
        Standing::NoCli(_) => Some(install_line(INSTALL, t)),
        // A phone has no shell, and no new app yet.
        _ if desk.native.is_none() && app_is_over(&standing) => {
            Some(install_line(INSTALL_NEW_APP, t))
        }
        _ => None,
    };
    if desk.phone.is_some() {
        let said = phone::Said {
            standing: &standing,
            title,
            detail,
            failed,
        };
        return phone::stage(&said, &acts, extra, t);
    }
    let details = desk.raw_failure(&standing).filter(|raw| *raw != detail);
    let said = dead_end::Stage {
        standing: &standing,
        title,
        detail,
        failed,
        details,
    };
    dead_end::desktop(desk, said, &acts, extra, t)
}

/// The stage's wait over panes that have no picture yet, or fading out
/// over the first one, centred where the placeholder stood.
pub(super) fn stage_wait(desk: &Desk, t: &Tokens) -> Option<El> {
    let stage = &desk.link.stage;
    // It comes and goes whole, at the step it was first drawn at.
    let (face, playing) = if stage.visible {
        let playing = (stage.step == stage.first).then_some(&stage.fade);
        (wait::shown(desk, &desk.standing(), t), playing)
    } else {
        let (_, _, leaving) = stage.leaving.as_ref()?;
        (wait::leaving(desk, t)?, Some(leaving))
    };
    let wait = rune::el()
        .key("stage-wait")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .child(face);
    Some(match playing {
        Some(playing) => super::motion::faded(wait, playing, t.motion.press, t),
        None => wait,
    })
}

/// Feedback in one pane whose first frame has not arrived. Leave a new split
/// quiet during the brief wait its neighbor is already moving through, and
/// every pane quiet while the stage says it for them all. Once shown, it
/// fades in and stays a moment, so it never blinks.
pub(super) fn opening(desk: &Desk, id: &ResourceId, p: &Tokens) -> Option<El> {
    if desk.opening_stalled(Some(id)) {
        return Some(stalled_pane(desk, p));
    }
    if desk.link.stage.visible || !(desk.opening_visible(id) || desk.pane_wait_holds(id)) {
        return None;
    }
    let font = if desk.phone.is_some() {
        p.phone.body
    } else {
        p.ty.caption
    };
    let words = text("Opening pane…")
        .key("pane-opening")
        .font(font)
        .color(p.roles.text.dim.paint())
        .align(rune::Align::Center)
        .wrap()
        .role("status");
    Some(match desk.link.stage.panes.waits.get(id) {
        Some((_, fade)) => super::motion::faded(words, fade, p.motion.press, p),
        None => words,
    })
}

fn stalled_pane(desk: &Desk, p: &Tokens) -> El {
    let standing = Standing::OpeningStalled;
    let remote = desk.machines.current.is_some();
    let (title, detail) = words(&standing, desk.machines.label(), remote);
    let actions = [refresh_streams(), choose_terminal().secondary()];
    if desk.phone.is_none() {
        let said = dead_end::Stage {
            standing: &standing,
            title: title.to_owned(),
            detail,
            failed: false,
            details: None,
        };
        return dead_end::desktop(desk, said, &actions, None, p);
    }
    let said = phone::Said {
        standing: &standing,
        title: title.to_owned(),
        detail,
        failed: false,
    };
    phone::stage(&said, &actions, None, p)
}

#[cfg(test)]
mod stage_tests;
#[cfg(test)]
mod tests;
