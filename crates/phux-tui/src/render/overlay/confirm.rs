//! Yes/no confirmation modals on ratcn's [`Dialog`](ratcn::Dialog): paste
//! protection, clipboard writes under `clipboard-write = "ask"`, and
//! `close-tab` / `kill-pane`, which name the terminals that end.
//!
//! Enter presses the focused button, initially Cancel or Deny. Tab or the
//! mouse selects an action; `y` confirms, Esc or `n` drops the held command.

use std::collections::BTreeMap;

use phux_client_core::engine::ClipboardText;
use phux_config::keybind::ResolvedAction;
use phux_protocol::ResourceId;
use phux_protocol::input::key::{KeyAction, KeyEvent, ModSet};
use phux_protocol::input::mouse::MouseEvent;
use phux_protocol::input::paste::PasteEvent;
use ratatui::layout::Rect;
use ratcn::Button;
use ratcn::runtime::{DeclareCtx, Event, EventResult, FocusState, KeyCode};

use super::dialog::{
    CHROME_ROWS, DialogSurface, Shown, dialog, dialog_lifecycle, dialog_width, fit_description,
};
use super::widgets::{dialog_actions, stack_dialog_actions};
use super::{OverlayCommand, RenderOverlay};
use crate::render::Theme;
use crate::render::kit;

/// The arg `close-tab` and `kill-pane` carry once confirmed: the selectors
/// of exactly the terminals the confirm named.
pub(crate) const KILL_TARGETS_ARG: &str = "terminals";

/// Most "also shown" lines listed before the rest are counted.
const MAX_SHARED_LINES: usize = 4;

/// One terminal the kill would end that another view also shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SharedTarget {
    /// The terminal's label, e.g. `pane 3`.
    pub(crate) label: String,
    /// Where else it is shown, e.g. `window build`, `session notes`.
    pub(crate) elsewhere: Vec<String>,
}

const DIALOG: &str = "confirm";
const YES: &str = "yes";
const NO: &str = "no";

/// What the dialog's buttons and focus traversal ask for.
#[derive(Debug, Clone)]
enum Msg {
    Focus(FocusState),
    Yes,
    No,
}

/// The two buttons: confirming label, declining label, and whether
/// confirming destroys something (the button paints destructive).
#[derive(Debug, Clone, Copy)]
struct Buttons {
    yes: &'static str,
    no: &'static str,
    destructive: bool,
}

/// Holds one command until the user confirms or drops it.
pub(crate) struct ConfirmOverlay {
    title: &'static str,
    lines: Vec<String>,
    buttons: Buttons,
    on_yes: OverlayCommand,
    /// Set for a question that a program raised, while the person may type.
    shown: Option<Shown>,
    focus: FocusState,
    ui: DialogSurface<FocusState, Msg>,
}

impl std::fmt::Debug for ConfirmOverlay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // `on_yes` is elided: it can hold clipboard text.
        f.debug_struct("ConfirmOverlay")
            .field("title", &self.title)
            .field("lines", &self.lines)
            .field("buttons", &self.buttons)
            .finish_non_exhaustive()
    }
}

impl Clone for ConfirmOverlay {
    /// A fresh dialog holding the same command; ratcn's retained surface is
    /// per instance and is rebuilt on the clone's first frame.
    fn clone(&self) -> Self {
        let mut out = Self::new(
            self.title,
            self.lines.clone(),
            self.buttons,
            self.on_yes.clone(),
            &self.ui.theme,
        );
        out.shown = self.shown;
        out.ui.breakpoints = self.ui.breakpoints;
        out
    }
}

impl ConfirmOverlay {
    fn new(
        title: &'static str,
        lines: Vec<String>,
        buttons: Buttons,
        on_yes: OverlayCommand,
        theme: &Theme,
    ) -> Self {
        Self {
            title,
            lines,
            buttons,
            on_yes,
            shown: None,
            focus: FocusState::intent([DIALOG, NO]),
            ui: DialogSurface::new(theme, |focus| focus, Msg::Focus),
        }
    }

    /// Ask before delivering `paste` of `lines` lines; `bracketed` is the
    /// pane's DEC 2004 state, which decides what the warning says.
    #[must_use]
    pub(crate) fn paste(paste: PasteEvent, lines: usize, bracketed: bool, theme: &Theme) -> Self {
        let message = if bracketed {
            "This paste can end bracketed paste early and run commands.".to_owned()
        } else if lines == 1 {
            "The line break will press Enter in the pane.".to_owned()
        } else {
            format!("{lines} lines will be typed into the pane and may run commands.")
        };
        let on_yes = OverlayCommand::Paste(paste);
        let buttons = Buttons {
            yes: "Paste",
            no: "Cancel",
            destructive: false,
        };
        Self::new("Paste?", vec![message], buttons, on_yes, theme)
    }

    /// Ask before `source` (a pane label) sets the clipboard to `text`.
    /// Allowing waits for [`Shown::can_allow`].
    #[must_use]
    pub(crate) fn clipboard(source: &str, text: ClipboardText, theme: &Theme) -> Self {
        let message = format!(
            "{source} wants to set the clipboard ({} bytes)",
            text.0.len()
        );
        let on_yes = OverlayCommand::SetClipboard(text);
        let buttons = Buttons {
            yes: "Allow",
            no: "Deny",
            destructive: false,
        };
        Self {
            shown: Some(Shown::now()),
            ..Self::new("Clipboard?", vec![message], buttons, on_yes, theme)
        }
    }

    /// Show an answer whole before `action` types it.
    pub(crate) fn answer(text: &str, action: ResolvedAction, theme: &Theme) -> Self {
        let buttons = Buttons {
            yes: "Send",
            no: "Cancel",
            destructive: false,
        };
        let on_yes = OverlayCommand::Commit(action);
        Self::new(
            "Send this answer?",
            vec![text.to_owned()],
            buttons,
            on_yes,
            theme,
        )
    }

    /// Ask before terminating `targets`, the terminals of window `window`;
    /// `shared` names those also shown elsewhere.
    #[must_use]
    pub(crate) fn kill_window(
        window: &str,
        targets: &[ResourceId],
        shared: &[SharedTarget],
        theme: &Theme,
    ) -> Self {
        let line = Self::ends_in_tab(window, targets.len());
        Self::kill("close-tab", "Kill tab", targets, line, shared, theme)
    }

    /// What ending the `count` terminals of tab `window` says; an empty name
    /// is the tab on screen.
    pub(crate) fn ends_in_tab(window: &str, count: usize) -> String {
        let noun = if count == 1 { "terminal" } else { "terminals" };
        if window.is_empty() {
            format!("End {count} {noun} in this tab.")
        } else {
            format!("End {count} {noun} in tab {window}.")
        }
    }

    /// Ask before terminating `target`, the focused pane's terminal, named
    /// `label` (e.g. `pane 3`); `shared` names it when shown elsewhere.
    #[must_use]
    pub(crate) fn kill_pane(
        label: &str,
        target: &ResourceId,
        shared: &[SharedTarget],
        theme: &Theme,
    ) -> Self {
        let line = format!("End {label} and what runs in it.");
        let targets = std::slice::from_ref(target);
        Self::kill("kill-pane", "Kill pane", targets, line, shared, theme)
    }

    fn kill(
        action: &str,
        verb: &'static str,
        targets: &[ResourceId],
        first: String,
        shared: &[SharedTarget],
        theme: &Theme,
    ) -> Self {
        let mut lines = vec![first];
        for target in shared.iter().take(MAX_SHARED_LINES) {
            lines.push(format!(
                "{} is also shown in {}",
                target.label,
                target.elsewhere.join(", ")
            ));
        }
        if shared.len() > MAX_SHARED_LINES {
            lines.push(format!(
                "{} more shown elsewhere",
                shared.len() - MAX_SHARED_LINES
            ));
        }
        let selectors = targets
            .iter()
            .map(|id| toml::Value::String(selector(id)))
            .collect();
        let action = crate::attach::resolved(
            action,
            BTreeMap::from([(KILL_TARGETS_ARG.to_owned(), toml::Value::Array(selectors))]),
        );
        Self::destructive_action(verb, verb, lines, action, theme)
    }

    /// Confirm a destructive action whose target and arguments are already pinned.
    pub(crate) fn destructive_action(
        title: &'static str,
        verb: &'static str,
        lines: Vec<String>,
        action: ResolvedAction,
        theme: &Theme,
    ) -> Self {
        Self::new(
            title,
            lines,
            Buttons {
                yes: verb,
                no: "Cancel",
                destructive: true,
            },
            OverlayCommand::Commit(action),
            theme,
        )
    }

    /// The lines the modal shows, top to bottom.
    #[cfg(test)]
    pub(crate) fn lines(&self) -> &[String] {
        &self.lines
    }

    fn modal_area(&self, outer: Rect) -> Rect {
        let wide = dialog_width(outer, 40, self.ui.breakpoints);
        let chrome_rows = CHROME_ROWS
            + u16::from(stack_dialog_actions(
                wide,
                self.buttons.no,
                self.buttons.yes,
            ));
        fit_description(outer, wide, &self.lines.join("\n"), chrome_rows)
    }

    /// Declare the dialog filling `area` (the modal rect).
    fn declare(&self, area: Rect) -> impl FnMut(&mut DeclareCtx<'_, FocusState, Msg>) + use<> {
        let title = self.title;
        let description = self.lines.join("\n");
        let Buttons {
            yes,
            no,
            destructive,
        } = self.buttons;
        let stacked = stack_dialog_actions(area.width, no, yes);
        move |ctx| {
            let confirm = Button::new(yes).on_press(|| Msg::Yes);
            let confirm = if destructive {
                confirm.destructive()
            } else {
                confirm
            };
            let cancel = Button::new(no).secondary().on_press(|| Msg::No);
            let dialog = dialog(title, area)
                .description(description.clone())
                .on_dismiss(|| Msg::No);
            let dialog = dialog_actions(dialog, (NO, cancel), (YES, confirm), stacked);
            ctx.component(DIALOG, dialog, area);
        }
    }

    /// The held command, unless it is too early to allow it.
    fn yes(&self) -> OverlayCommand {
        if self.shown.is_none_or(Shown::can_allow) {
            self.on_yes.clone()
        } else {
            OverlayCommand::Stay
        }
    }

    /// Route one ratcn event and fold its message into a command.
    fn route(&mut self, event: Event) -> OverlayCommand {
        let area = self.modal_area(self.ui.viewport());
        let declare = self.declare(area);
        match self.ui.route(event, &self.focus, declare) {
            EventResult::Emit(Msg::Focus(focus)) => {
                self.focus = focus;
                OverlayCommand::Stay
            }
            EventResult::Emit(Msg::Yes) => self.yes(),
            EventResult::Emit(Msg::No) => OverlayCommand::Dismiss,
            EventResult::Consumed | EventResult::Ignored => OverlayCommand::Stay,
        }
    }
}

/// The canonical selector of `id`: `@N`, or `host/@N` for a satellite.
pub(crate) fn selector(id: &ResourceId) -> String {
    match id {
        ResourceId::Local { id } => format!("@{id}"),
        ResourceId::Satellite { host, id } => format!("{host}/@{id}"),
    }
}

impl RenderOverlay for ConfirmOverlay {
    dialog_lifecycle!(ui, focus, modal_area, declare);

    fn asks(&self) -> bool {
        true
    }

    fn handle_key(&mut self, key: &KeyEvent) -> OverlayCommand {
        if key.action != KeyAction::Press {
            return OverlayCommand::Stay;
        }
        let Some(event @ Event::Key(input)) = kit::key(key) else {
            return OverlayCommand::Stay;
        };
        match input.code {
            KeyCode::Esc => OverlayCommand::Dismiss,
            _ if key
                .mods
                .intersects(ModSet::CTRL | ModSet::ALT | ModSet::SUPER) =>
            {
                OverlayCommand::Stay
            }
            // Recognize the typed letter rather than the keyboard position.
            KeyCode::Char('y' | 'Y') => self.yes(),
            KeyCode::Char('n' | 'N') => OverlayCommand::Dismiss,
            // Stray spaces must not operate a button in a held paste.
            KeyCode::Char(' ') => OverlayCommand::Stay,
            _ => self.route(event),
        }
    }

    fn handle_mouse(&mut self, mouse: &MouseEvent) -> OverlayCommand {
        kit::mouse(mouse).map_or(OverlayCommand::Stay, |event| self.route(event))
    }
}

#[cfg(test)]
mod tests {
    use phux_protocol::ids::SatelliteHost;
    use phux_protocol::input::key::PhysicalKey;
    use phux_protocol::input::paste::PasteTrust;

    use super::*;
    use crate::test_util::{press, rendered};

    mod interaction;

    #[test]
    fn the_dialog_paints_its_title_message_and_both_buttons() {
        let out = rendered(&clipboard(), 80, 24);
        assert!(out.contains("Clipboard?"), "{out}");
        assert!(out.contains("pane 3 wants to set the clipboard"), "{out}");
        assert!(out.contains("Allow") && out.contains("Deny"), "{out}");
    }

    #[test]
    fn space_never_confirms_a_held_paste() {
        let mut overlay = ConfirmOverlay::paste(paste(b"rm -rf ~\n"), 1, false, &Theme::default());
        let space = crate::test_util::press_text(PhysicalKey::Space, Some(" "));
        assert_eq!(overlay.handle_key(&space), OverlayCommand::Stay);
    }

    fn paste(data: &[u8]) -> PasteEvent {
        PasteEvent {
            trust: PasteTrust::Trusted,
            data: data.to_vec(),
        }
    }

    fn new_clipboard() -> ConfirmOverlay {
        let text = ClipboardText("secret".to_owned());
        ConfirmOverlay::clipboard("pane 3", text, &Theme::default())
    }

    /// The same after the pause.
    fn clipboard() -> ConfirmOverlay {
        let mut overlay = new_clipboard();
        overlay.shown = overlay.shown.map(Shown::armed);
        overlay
    }

    fn kill_window(shared: &[SharedTarget]) -> ConfirmOverlay {
        let targets = vec![
            ResourceId::local(1),
            ResourceId::satellite(SatelliteHost::new("edge"), 9),
        ];
        ConfirmOverlay::kill_window("build", &targets, shared, &Theme::default())
    }

    fn kill_args(command: OverlayCommand) -> (String, Option<toml::Value>) {
        let OverlayCommand::Commit(action) = command else {
            panic!("commit");
        };
        (action.action, action.args.get(KILL_TARGETS_ARG).cloned())
    }

    #[test]
    fn the_paste_message_names_what_will_happen() {
        let theme = Theme::default();
        let lines =
            |n, bracketed| ConfirmOverlay::paste(paste(b"ls\n"), n, bracketed, &theme).lines;
        assert_eq!(
            lines(2, false),
            ["2 lines will be typed into the pane and may run commands."]
        );
        assert_eq!(
            lines(1, false),
            ["The line break will press Enter in the pane."]
        );
        assert_eq!(
            lines(1, true),
            ["This paste can end bracketed paste early and run commands."]
        );
    }

    #[test]
    fn the_clipboard_message_hides_the_text() {
        assert_eq!(
            clipboard().lines,
            ["pane 3 wants to set the clipboard (6 bytes)"]
        );
        assert!(!format!("{:?}", clipboard()).contains("secret"));
    }

    #[test]
    fn a_kill_commits_its_exact_targets() {
        assert_eq!(
            kill_args(kill_window(&[]).handle_key(&press(PhysicalKey::Y))),
            (
                "close-tab".to_owned(),
                Some(toml::Value::Array(vec![
                    toml::Value::String("@1".to_owned()),
                    toml::Value::String("edge/@9".to_owned()),
                ]))
            )
        );
        let mut pane =
            ConfirmOverlay::kill_pane("pane 3", &ResourceId::local(3), &[], &Theme::default());
        assert_eq!(pane.lines, ["End pane 3 and what runs in it."]);
        assert_eq!(
            kill_args(pane.handle_key(&press(PhysicalKey::Y))),
            (
                "kill-pane".to_owned(),
                Some(toml::Value::Array(vec![toml::Value::String(
                    "@3".to_owned()
                )]))
            )
        );
    }

    #[test]
    fn the_kill_message_counts_terminals_and_names_shared_ones() {
        assert_eq!(kill_window(&[]).lines, ["End 2 terminals in tab build."]);
        let shared = SharedTarget {
            label: "pane 1".to_owned(),
            elsewhere: vec!["window logs".to_owned(), "session notes".to_owned()],
        };
        assert_eq!(
            kill_window(std::slice::from_ref(&shared)).lines[1],
            "pane 1 is also shown in window logs, session notes"
        );
        let lines = kill_window(&vec![shared; 6]).lines;
        assert_eq!(lines.len(), 1 + 4 + 1);
        assert_eq!(lines[5], "2 more shown elsewhere");
    }
}
