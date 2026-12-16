//! Prompt overlay: a ratcn [`Input`] in a [`Dialog`](ratcn::Dialog), committing
//! `action { arg_key: <text> }`.
//!
//! Enter commits; a blank field stays open with an inline error; Esc and
//! `Cancel` dismiss; Tab is inert so shell habit cannot focus Cancel. On top
//! of ratcn's readline set, `C-u` kills to the start and Ctrl+Backspace is a
//! Backspace. Pastes and multi-character key text insert literally.

use std::collections::BTreeMap;

use phux_protocol::input::key::{KeyAction, KeyEvent, ModSet, PhysicalKey};
use phux_protocol::input::mouse::MouseEvent;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::Line;
use ratcn::runtime::{DeclareCtx, Event, EventResult, FocusState};
use ratcn::text_edit::Editor;
use ratcn::{Button, Input, InputState};

use super::dialog::{DialogSurface, center_dialog, dialog, dialog_lifecycle, dialog_width};
use super::widgets::{dialog_actions, stack_dialog_actions};
use super::{OverlayCommand, RenderOverlay};
use crate::render::kit;
use crate::render::{Theme, clip_text};

const DIALOG: &str = "prompt";
const INPUT: &str = "input";
const CANCEL: &str = "cancel";
const COMMIT: &str = "commit";
const CANCEL_LABEL: &str = "Cancel";

/// Rows a one-field ratcn dialog takes: border and padding above and
/// below, the field, its validation row, the gap, and the button row.
const PROMPT_ROWS: u16 = 2 + 2 + 2 + 1 + 1;

/// What the prompt's ratcn surface tracks between frames.
#[derive(Debug)]
struct Model {
    focus: FocusState,
    input: InputState,
    submitted: bool,
}

/// What the field, the buttons, and focus traversal ask for.
#[derive(Debug, Clone)]
enum Msg {
    Focus(FocusState),
    Input(InputState),
    Submit,
    Cancel,
}

/// A single-line text-input modal that commits to an action.
#[derive(Debug)]
pub(crate) struct PromptOverlay {
    /// Modal title (e.g. `"Rename tab"`).
    title: String,
    /// The action name to run on commit (e.g. `"rename-tab"`).
    action: String,
    /// The committing button's label, naming what Enter does (`Rename`).
    verb: std::borrow::Cow<'static, str>,
    /// Dim text shown while the input is empty, saying what it wants.
    placeholder: std::borrow::Cow<'static, str>,
    /// The arg key the typed text is bound to (e.g. `"name"`).
    arg_key: String,
    /// Args committed beside the text.
    fixed: BTreeMap<String, toml::Value>,
    /// Whether an empty field is an answer (a Lua question) rather than a
    /// mistake.
    allow_empty: bool,
    model: Model,
    ui: DialogSurface<Model, Msg>,
}

/// `initial` as the field's text, all selected when there is any: typing
/// replaces a pre-filled name (as every rename field does), while an arrow
/// key keeps it to edit.
fn selected(initial: &str) -> InputState {
    let state = InputState::new(initial);
    if initial.is_empty() {
        return state;
    }
    let mut editor = state.editor().clone();
    editor.select_all();
    InputState::from_editor(editor)
}

impl PromptOverlay {
    /// A prompt committing `action { arg_key: <text> }`, pre-filled with
    /// `initial`.
    #[must_use]
    pub(crate) fn new(
        title: &str,
        action: &str,
        arg_key: &str,
        initial: &str,
        theme: &Theme,
    ) -> Self {
        Self {
            title: title.to_owned(),
            action: action.to_owned(),
            verb: "OK".into(),
            placeholder: "".into(),
            arg_key: arg_key.to_owned(),
            fixed: BTreeMap::new(),
            allow_empty: false,
            model: Model {
                focus: FocusState::intent([DIALOG, INPUT]),
                input: selected(initial),
                submitted: false,
            },
            ui: DialogSurface::new(theme, |m: &Model| &m.focus, Msg::Focus),
        }
    }

    /// The `rename-tab` prompt, pre-filled with the window's current
    /// name (empty for an auto-named tab) and styled with `theme`.
    #[must_use]
    pub(crate) fn rename_window(current_name: &str, theme: &Theme) -> Self {
        Self {
            verb: "Rename".into(),
            placeholder: "Tab name".into(),
            ..Self::new("Rename tab", "rename-tab", "name", current_name, theme)
        }
    }

    /// The `rename-session` prompt, pre-filled with the current name.
    #[must_use]
    pub(crate) fn rename_session(current_name: &str, theme: &Theme) -> Self {
        Self {
            verb: "Rename".into(),
            placeholder: "Session name".into(),
            ..Self::new(
                "Rename session",
                "rename-session",
                "name",
                current_name,
                theme,
            )
        }
    }

    /// The `new-session` prompt; committing re-attaches to the new session.
    #[must_use]
    pub(crate) fn new_session(theme: &Theme) -> Self {
        Self {
            verb: "Create".into(),
            placeholder: "Session name".into(),
            ..Self::new("New session", "new-session", "name", "", theme)
        }
    }

    /// The `popup` prompt; committing runs the command in a floating pane.
    #[must_use]
    pub(crate) fn popup(theme: &Theme) -> Self {
        Self {
            verb: "Run".into(),
            placeholder: "Shell command".into(),
            ..Self::new("Run command in popup", "popup", "command", "", theme)
        }
    }

    /// The `new-worktree` prompt; committing creates the worktree and
    /// switches to its session.
    #[must_use]
    pub(crate) fn new_worktree(theme: &Theme) -> Self {
        Self {
            verb: "Create".into(),
            placeholder: "Branch name".into(),
            ..Self::new("New worktree", "new-worktree", "branch", "", theme)
        }
    }

    /// The `find-in-panes` prompt; committing searches every pane.
    #[must_use]
    pub(crate) fn find_in_panes(theme: &Theme) -> Self {
        Self {
            verb: "Find".into(),
            placeholder: "Text to find".into(),
            ..Self::new("Find in all panes", "find-in-panes", "text", "", theme)
        }
    }

    /// Commit these args too, beside the typed text.
    #[must_use]
    pub(crate) fn with_args(mut self, args: BTreeMap<String, toml::Value>) -> Self {
        self.fixed = args;
        self
    }

    /// Commit an empty field instead of asking for text.
    #[must_use]
    pub(crate) const fn allowing_empty(mut self) -> Self {
        self.allow_empty = true;
        self
    }

    /// Override the empty-field hint and submit button independently.
    #[must_use]
    pub(crate) fn with_labels(
        mut self,
        placeholder: Option<String>,
        confirm: Option<String>,
    ) -> Self {
        if let Some(hint) = placeholder {
            self.placeholder = hint.into();
        }
        if let Some(label) = confirm {
            self.verb = label.into();
        }
        self
    }

    /// Reject a blank submission in place, putting the caret back in the field.
    fn submit(&mut self) -> OverlayCommand {
        let text = self.model.input.value();
        if text.trim().is_empty() && !self.allow_empty {
            self.model.submitted = true;
            self.model.focus = FocusState::intent([DIALOG, INPUT]);
            return OverlayCommand::Stay;
        }
        let mut args = self.fixed.clone();
        args.insert(self.arg_key.clone(), toml::Value::String(text.to_owned()));
        OverlayCommand::Commit(crate::attach::resolved(&self.action, args))
    }

    fn validation_message(&self) -> Option<&'static str> {
        (self.model.submitted && self.model.input.value().trim().is_empty()).then_some({
            match self.arg_key.as_str() {
                "name" => "Enter a name.",
                "branch" => "Enter a branch name.",
                "command" => "Enter a command.",
                _ => "Enter a value.",
            }
        })
    }

    fn modal_area(&self, outer: Rect) -> Rect {
        let width = dialog_width(outer, 40, self.ui.breakpoints);
        let stacked = stack_dialog_actions(width, CANCEL_LABEL, &self.verb);
        center_dialog(outer, width, PROMPT_ROWS + u16::from(stacked))
    }

    /// Declare the dialog filling `area` (the modal rect).
    fn declare(&self, area: Rect) -> impl FnMut(&mut DeclareCtx<'_, Model, Msg>) + use<> {
        let title = self.title.clone();
        let placeholder = self.placeholder.clone();
        let verb = self.verb.clone();
        let stacked = stack_dialog_actions(area.width, CANCEL_LABEL, &verb);
        let error = self.validation_message();
        let error_style = Style::default().fg(self.ui.theme.error);
        move |ctx| {
            let placeholder = placeholder.clone();
            let dialog = dialog(title.clone(), area)
                .on_dismiss(|| Msg::Cancel)
                .content(2, move |ctx| {
                    let row = ctx.area();
                    // A viewport too short for the field: ratcn's input writes its
                    // placeholder without clipping, so declare nothing.
                    if row.height == 0 || row.width == 0 || row.y >= area.bottom() {
                        return;
                    }
                    let field = Input::new()
                        .value(|m: &Model| &m.input, Msg::Input)
                        .placeholder(placeholder.clone())
                        .on_submit(|| Msg::Submit);
                    ctx.component(INPUT, field, Rect::new(row.x, row.y, row.width, 1));
                    if let Some(error) = error.filter(|_| row.height > 1) {
                        let label = clip_text(error, usize::from(row.width));
                        let validation = Rect::new(row.x, row.y + 1, row.width, 1);
                        ctx.paint_widget(Line::styled(label, error_style), validation);
                    }
                });
            let cancel = Button::new(CANCEL_LABEL)
                .secondary()
                .on_press(|| Msg::Cancel);
            let commit = Button::new(verb.as_ref()).on_press(|| Msg::Submit);
            let dialog = dialog_actions(dialog, (CANCEL, cancel), (COMMIT, commit), stacked);
            ctx.component(DIALOG, dialog, area);
        }
    }

    /// Route one ratcn event and fold its message into a command.
    fn route(&mut self, event: Event) -> OverlayCommand {
        let area = self.modal_area(self.ui.viewport());
        let declare = self.declare(area);
        match self.ui.route(event, &self.model, declare) {
            EventResult::Emit(Msg::Focus(focus)) => {
                self.model.focus = focus;
                OverlayCommand::Stay
            }
            EventResult::Emit(Msg::Input(input)) => {
                self.model.input = input;
                OverlayCommand::Stay
            }
            EventResult::Emit(Msg::Submit) => self.submit(),
            EventResult::Emit(Msg::Cancel) => OverlayCommand::Dismiss,
            EventResult::Consumed | EventResult::Ignored => OverlayCommand::Stay,
        }
    }
}

/// `text` inserted at the field's cursor exactly as given, minus control
/// characters (a paste, or key text ratcn has no single key for).
pub(super) fn insert_literal(input: &InputState, text: &str) -> InputState {
    let clean: String = text.chars().filter(|c| !c.is_control()).collect();
    edited(input, |editor| {
        editor.insert_str(clean);
    })
}

/// `input` after `edit` is applied to a copy of its editor.
fn edited(input: &InputState, edit: impl FnOnce(&mut Editor<'static>)) -> InputState {
    let mut editor = input.editor().clone();
    edit(&mut editor);
    InputState::from_editor(editor)
}

/// A key for a focused text field: either applied to `input` here (the
/// readline edits ratcn's editor leaves out, and key text ratcn has no
/// single key for), or the ratcn event to route.
pub(super) fn field_key(input: &mut InputState, key: &KeyEvent) -> Option<Event> {
    let ctrl = key.mods.contains(ModSet::CTRL);
    // Only typed text replaces a selected pre-filled name; any other key
    // (an arrow, Backspace, a readline kill) first drops the selection and
    // then edits the text as it stands.
    if input.editor().is_selecting() && !is_typed_text(key) {
        *input = edited(input, Editor::cancel_selection);
    }
    if ctrl && key.key == PhysicalKey::U {
        *input = edited(input, |editor| {
            editor.delete_line_by_head();
        });
        return None;
    }
    if ctrl && matches!(key.key, PhysicalKey::Backspace) {
        // BS (0x08) decodes as Ctrl+Backspace; it is a plain Backspace here.
        let plain = KeyEvent {
            mods: key.mods - ModSet::CTRL,
            ..key.clone()
        };
        return kit::key(&plain);
    }
    let event = kit::key(key);
    if event.is_none()
        && is_typed_text(key)
        && let Some(text) = key.text.as_deref()
    {
        *input = insert_literal(input, text);
    }
    event
}

/// Whether `key` types printable text rather than editing or moving.
fn is_typed_text(key: &KeyEvent) -> bool {
    !key.mods.intersects(ModSet::CTRL | ModSet::ALT)
        && key
            .text
            .as_deref()
            .is_some_and(|text| !text.is_empty() && !text.chars().any(char::is_control))
}

impl RenderOverlay for PromptOverlay {
    dialog_lifecycle!(ui, model, modal_area, declare);

    fn handle_paste(&mut self, text: &str) {
        self.model.input = insert_literal(&self.model.input, text);
    }

    fn handle_key(&mut self, key: &KeyEvent) -> OverlayCommand {
        // A held key cannot double-submit, and composition belongs to the IME.
        if key.action != KeyAction::Press || key.composing {
            return OverlayCommand::Stay;
        }
        if key.key == PhysicalKey::Escape {
            return OverlayCommand::Dismiss;
        }
        // Tab stays inert, as it always was: focus never leaves the field by
        // keyboard, so a Tab pressed out of shell habit cannot turn the
        // next Enter into Cancel. The buttons remain clickable.
        if key.key == PhysicalKey::Tab {
            return OverlayCommand::Stay;
        }
        let on_field = self.model.focus.contains_path([DIALOG, INPUT]);
        let event = if on_field {
            field_key(&mut self.model.input, key)
        } else {
            kit::key(key)
        };
        event.map_or(OverlayCommand::Stay, |event| {
            self.route(kit::plain_enter(event))
        })
    }

    fn handle_mouse(&mut self, mouse: &MouseEvent) -> OverlayCommand {
        kit::mouse(mouse).map_or(OverlayCommand::Stay, |event| self.route(event))
    }
}

#[cfg(test)]
mod tests;
