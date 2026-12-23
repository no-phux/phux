//! What floats over the window: toasts, the confirm card, menus, the
//! title bar, the palette's results as they filter, Settings' sections and
//! the Inbox closing up behind an answer.

use phux_config_core::rune::TitleBar;
use rune::motion_gate::{AllowRow, Job, Recording, Run};
use rune::{Key, KeyEvent, Mods, Runtime};

use super::{Stage, cell};
use crate::desk::{Desk, NoticeKind};
use crate::keys::Shortcut;
use crate::test_support::server::agent;

pub(super) fn cells() -> Vec<(String, Job)> {
    vec![
        cell("toast/appears", toast_appears),
        cell("toast/stacks", toast_stacks),
        cell("toast/expires", toast_expires),
        cell("toast/dismissed", toast_dismissed),
        cell("notices/question-lifts", question_lifts),
        cell("notices/update-joins", update_joins),
        cell("confirm/open-cancel", confirm),
        cell("menu/open-close", menu),
        cell("titlebar/hover", titlebar_hover),
        cell("palette/query", palette_query),
        cell("palette/arrows", palette_arrows),
        cell("settings/sections", settings_sections),
        cell("inbox/answered", inbox_answered),
        cell("which-key/waited", which_key_waited),
        cell("which-key/fast", which_key_fast),
    ]
}

pub(super) fn allow() -> Vec<AllowRow> {
    vec![
        AllowRow::new(
            "ink-overlap",
            "ask-@",
            "notices/question-lifts",
            "a dismissed toast fades where it stood while the question above \
             closes up into its place, as the stack's rows close over one \
             leaving; the toast's last faint frame meets the card's chips",
        )
        .max(1),
        AllowRow::new(
            "ink-overlap",
            "titlebar-machine-switch/",
            "inbox/answered",
            "with the sidebar folded the inbox drops from the title bar's \
             inbox button, over the host beside it, for its first frames",
        )
        .max(4),
    ]
}

/// A bare key, as a person presses it.
fn key(rt: &mut Runtime<Desk>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
}

impl Stage {
    /// A person presses `k` alone, then `secs` play.
    pub(super) fn tap_key(&mut self, k: Key, secs: f64) -> &mut Self {
        let what = format!("{k:?}");
        self.act(&what, move |rt| key(rt, k));
        self.play(secs);
        self
    }

    /// A person types `words` a letter at a time, `gap` seconds apart,
    /// then `secs` play.
    pub(super) fn type_words(&mut self, words: &str, gap: f64, secs: f64) -> &mut Self {
        for c in words.chars() {
            self.tap_key(Key::Text(c.to_string()), gap);
        }
        self.play(secs);
        self
    }

    /// A person clicks the element keyed `target`, then `secs` play.
    fn click(&mut self, target: &str, secs: f64) -> &mut Self {
        self.run
            .act(&format!("click {target}"), |rt| Run::tap(rt, target));
        self.play(secs);
        self
    }
}

fn say(text: &'static str) -> impl FnOnce(&mut Desk) {
    move |d| d.say(NoticeKind::Info, text)
}

fn toast_appears() -> Recording {
    let mut s = Stage::new(false);
    s.arrive(say("Copied 3 lines"), 1.2);
    s.done()
}

fn toast_stacks() -> Recording {
    let mut s = Stage::new(false);
    s.arrive(say("Copied 3 lines"), 0.6)
        .arrive(say("Saved the layout as phux"), 1.2);
    s.done()
}

/// An info toast goes on its own once its time is up, nothing pressed.
fn toast_expires() -> Recording {
    let mut s = Stage::new(false);
    s.arrive(say("Copied 3 lines"), 7.0);
    s.done()
}

/// Its close button takes it.
fn toast_dismissed() -> Recording {
    let mut s = Stage::new(false);
    s.arrive(say("Copied 3 lines"), 1.0)
        .click("toast-close", 1.0);
    s.done()
}

/// The focused pane's agent asks, as the server says it.
fn asks(d: &mut Desk) {
    let Some(terminal) = d.connection.shown.as_ref().map(|s| s.resource.clone()) else {
        return;
    };
    d.activities.apply(
        &crate::test_support::server::agent_named(terminal.clone(), "claude-2", "blocked"),
        &[],
    );
    d.activities.apply(
        &phux_client_runtime::control::Event::AgentAsked {
            terminal_id: terminal,
            question_id: "release-review".into(),
            text: "Run the native input checks before publishing?".into(),
            suggestions: vec!["Run the checks".into(), "Wait".into()],
            waiting_seconds: None,
            resource: None,
        },
        &[],
    );
}

/// A question joins the stack at its foot; a toast arriving under it
/// lifts it rather than covering it, and leaves, letting it back down.
fn question_lifts() -> Recording {
    let mut s = Stage::new(false);
    s.arrive(asks, 1.0)
        .arrive(say("Copied 3 lines"), 1.0)
        .click("toast-close", 1.0);
    s.done()
}

/// An update joins over a question and a toast, and is dismissed.
fn update_joins() -> Recording {
    let mut s = Stage::new(false);
    s.arrive(asks, 0.6)
        .arrive(say("Copied 3 lines"), 0.6)
        .arrive(
            |d| {
                d.updater.install = Ok("/not-an-installed-app".into());
                d.updater.staged = Some("999.0.0".into());
                d.updater.reopen();
            },
            1.0,
        );
    s.click("update-dismiss", 1.0);
    s.done()
}

/// Closing a terminal asks first; Escape keeps it.
fn confirm() -> Recording {
    let mut s = Stage::with(false, |d| d.settings.confirm_close = true);
    s.press(Shortcut::CloseTerminal, 1.0)
        .tap_key(Key::Escape, 1.0);
    s.done()
}

/// A secondary click in the terminal opens its menu; Escape shuts it.
fn menu() -> Recording {
    let mut s = Stage::new(false);
    s.act("secondary click", |rt| {
        let (x, y) = (640.0, 420.0);
        rt.pointer_move(x, y);
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
    });
    s.play(1.0);
    s.tap_key(Key::Escape, 1.0);
    s.done()
}

/// With the toolbar on hover, the pointer at the top edge brings the band
/// down; leaving takes it back up.
fn titlebar_hover() -> Recording {
    let mut s = Stage::with(false, |d| {
        d.settings.title_bar = TitleBar::Hover;
        d.settings.chrome.folded_tabs = false;
    });
    s.run
        .act("pointer to the top", |rt| rt.pointer_move(640.0, 2.0));
    s.play(1.0);
    s.run
        .act("pointer away", |rt| rt.pointer_move(640.0, 420.0));
    s.play(1.0);
    s.done()
}

/// A query typed into the palette filters its rows as the panel's height
/// eases to them; clearing it brings them back; Escape closes it.
fn palette_query() -> Recording {
    let mut s = Stage::new(false);
    s.press(Shortcut::Palette, 0.6)
        .type_words("cargo", 0.08, 0.8)
        .tap_key(Key::Backspace, 0.08)
        .tap_key(Key::Backspace, 0.08)
        .tap_key(Key::Backspace, 0.08)
        .tap_key(Key::Backspace, 0.08)
        .tap_key(Key::Backspace, 0.8)
        .tap_key(Key::Escape, 1.0);
    s.done()
}

/// The arrows move the selection pill down the rows and back.
fn palette_arrows() -> Recording {
    let mut s = Stage::new(false);
    s.press(Shortcut::Palette, 0.6)
        .tap_key(Key::Down, 0.3)
        .tap_key(Key::Down, 0.3)
        .tap_key(Key::Down, 0.5)
        .tap_key(Key::Up, 0.6)
        .tap_key(Key::Escape, 1.0);
    s.done()
}

/// Filter a section at typing speed, clear the search, then switch sections.
fn settings_sections() -> Recording {
    let mut s = Stage::new(false);
    s.press(Shortcut::Settings, 0.6)
        .click("settings-terminal", 0.8)
        .click("settings-query", 0.1)
        .type_words("font", 0.08, 0.4)
        .tap_key(Key::Backspace, 0.2)
        .click("settings-clear", 0.5)
        .click("settings-appearance", 0.8);
    s.done()
}

/// The agent in terminal `id` reports `state`.
fn reports(id: u32, kind: &'static str, state: &'static str) -> impl FnOnce(&mut Desk) {
    move |d| {
        d.activities.apply(&agent(id, kind, state), &[]);
    }
}

/// Two agents wait in the open Inbox; one is answered elsewhere and its
/// item goes, the one below closing the gap. The sidebar is folded: its
/// rows' words change with the same news, and they are its cells' to judge.
fn inbox_answered() -> Recording {
    let mut s = Stage::with(false, |d| d.set_sidebar_open(false));
    s.arrive(reports(6, "opencode", "blocked"), 0.6)
        .press(Shortcut::Inbox, 1.0)
        .arrive(reports(3, "codex", "working"), 1.2);
    s.done()
}

/// `ctrl+b` starts a sequence with two ways on.
fn sequences(d: &mut Desk) {
    let mut file = phux_config_core::RuneCfg::default();
    for (key, name) in [("ctrl+b>v", "split-right"), ("ctrl+b>%", "split-down")] {
        file.keys.chords.insert(key.to_owned(), name.to_owned());
    }
    d.features.keys = crate::keys::Keymap::from_file(&file);
}

/// A person presses Control-B.
fn ctrl_b(rt: &mut Runtime<Desk>) {
    let mods = Mods {
        ctrl: true,
        ..Mods::default()
    };
    rt.key(KeyEvent {
        key: Key::Text("b".into()),
        mods,
    });
}

/// Control-B, then a wait: the which-key panel fades in after its delay,
/// and Escape takes it away.
fn which_key_waited() -> Recording {
    let mut s = Stage::with(false, sequences);
    s.run.act("ctrl+b", ctrl_b);
    s.run.play(1.0);
    s.run.act("look", |rt| {
        assert!(rt.find("which-key").is_some(), "shown");
    });
    s.tap_key(Key::Escape, 1.0);
    s.done()
}

/// Control-B and the next key quickly: the panel never shows.
fn which_key_fast() -> Recording {
    let mut s = Stage::with(false, sequences);
    s.run.act("ctrl+b", ctrl_b);
    s.run.play(0.1);
    s.run.act("look", |rt| {
        assert!(rt.find("which-key").is_none(), "too soon");
    });
    s.tap_key(Key::Escape, 1.0);
    s.done()
}
