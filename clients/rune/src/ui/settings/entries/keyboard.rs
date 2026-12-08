//! Settings → Keyboard: one row per command, its shortcut a recorder.
//! Click it, press the keys; Escape cancels and Backspace takes the
//! shortcut away. A chord another command or a plugin action holds asks
//! before moving, and a changed row offers its default back.

use rune::{El, ShortcutError, col, row, text};
use rune_kit::{
    Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, ShortcutRecorder,
    ShortcutRecorderState,
};

use super::super::super::{ListRow, Rhythm, icons};
use crate::desk::Desk;
use crate::keys::{COMMANDS, Shortcut, command, command_id};
use crate::ui::tokens::layout::RECORDER as GEOMETRY;
use crate::ui::tokens::{Paint, Tokens};

/// More words search finds every shortcut row by.
const ALIASES: &str = "keyboard shortcut shortcuts keybinding keybindings key binding bindings hotkey chord rebind record";

/// The commands Keyboard lists: the palette's, on a desktop.
pub(super) fn commands(desk: &Desk) -> impl Iterator<Item = Shortcut> + '_ {
    let listed = COMMANDS
        .iter()
        .filter(|c| c.listed && c.action != Shortcut::Bare);
    listed.filter(|_| desk.phone.is_none()).map(|c| c.action)
}

/// What search reads in `action`'s row: its title, detail, shortcut and
/// the words that find any shortcut.
pub(super) fn searched(
    action: Shortcut,
    desk: &Desk,
) -> (&'static str, &'static str, String, &'static str) {
    let title = command(action).map_or("", |c| c.title);
    (title, DETAIL, desk.features.keys.hints(action), ALIASES)
}

const DETAIL: &str = "Click, then press the keys. Escape cancels; Backspace removes it.";

/// How many shortcuts are changed, as the category list says it.
pub(super) fn value(desk: &Desk) -> String {
    match desk.customized_count() {
        0 => "Defaults".to_owned(),
        n => format!("{n} changed"),
    }
}

/// A command's row: its title, a Restore button while changed, and its
/// recorder; under it, a conflict's question while one waits.
pub(super) fn key_row(action: Shortcut, desk: &Desk, t: &Tokens) -> El {
    let title = command(action).map_or("", |c| c.title);
    let id = command_id(action);
    let ui = &desk.settings_ui.keyboard;
    let state = (ui.recorders.get(&id).cloned())
        .unwrap_or_else(|| ShortcutRecorderState::new(desk.recorded_chord(action)));
    let conflict = ui.conflict.as_ref().filter(|c| c.action == action);
    let owner = conflict.map(|c| c.owner.clone());
    let named = owner.clone();
    let recorder = ShortcutRecorder::new(format!("key-{id}"), &state, move |d: &mut Desk| {
        d.shortcut_recorder(action)
    })
    .label(title)
    .on_change(move |d: &mut Desk, next, _| d.record_key(action, next))
    .error_message(move |error, chord| refusal(error, chord, named.as_deref()))
    .width(GEOMETRY.recorder_w)
    .build(&t.kit);
    let restore = desk.customized(action).then(|| {
        IconButton::new(&icons::REFRESH)
            .variant(IconButtonVariant::Ghost)
            .label(format!("Restore default shortcut for {title}"))
            .on_press(move |d: &mut Desk| d.restore_default_key(action))
            .build(&t.kit)
            .key(format!("key-restore-{id}"))
            .help("Restore Default Shortcut")
    });
    let trailing = row()
        .gap(t.space.s1)
        .items_center()
        .children(restore)
        .child(recorder);
    let line = ListRow::new(format!("key-row-{id}"), title, Rhythm::form(t.touch()))
        .trailing(trailing)
        .description(DETAIL)
        .build(t);
    match owner {
        Some(owner) => col().w_full().child(line).child(question(&owner, t)),
        None => line,
    }
}

/// Why a chord can't be this command's, in words.
fn refusal(error: &ShortcutError, chord: Option<&rune::Shortcut>, owner: Option<&str>) -> String {
    let keys = chord.map(|c| crate::keys::display(&c.to_string()));
    match (error, keys, owner) {
        (ShortcutError::Conflict, Some(keys), Some(owner)) => format!("{keys} is used by {owner}."),
        (ShortcutError::Unsupported, Some(keys), _) => {
            format!("The system keeps {keys} for itself.")
        }
        _ => rune_kit::shortcut_error_message(error, chord),
    }
}

/// The conflict's question: take the chord from `owner`, or leave both as
/// they were.
fn question(owner: &str, t: &Tokens) -> El {
    let s = &t.space;
    let button = |label: &'static str, key: &'static str, variant, press: fn(&mut Desk)| {
        Button::new(label)
            .variant(variant)
            .control_size(ControlSize::Small)
            .on_press(press)
            .build(&t.kit)
            .key(key)
    };
    let use_new = button(
        "Use New Shortcut",
        "key-use-new",
        ButtonVariant::Submit,
        Desk::use_new_shortcut,
    );
    let keep = button(
        "Keep Previous",
        "key-keep",
        ButtonVariant::Ghost,
        Desk::keep_previous_shortcut,
    );
    row()
        .key("key-conflict")
        .role("alert")
        .w_full()
        .flex_wrap()
        .gap(s.s2)
        .items_center()
        .px(s.s4)
        .pb(s.s3)
        .child(
            text(format!("Already used by {owner}. Use it here instead?"))
                .font(t.ty.caption)
                .color(t.roles.text.dim.paint())
                .wrap()
                .grow(1.0),
        )
        .child(keep)
        .child(use_new)
}
