//! Target-bound synchronous native input. `UIKit` can ask about its document
//! during a callback: never queue an unaddressed edit for a later Rune frame.
use phux_config_core::rune::OptionAsMeta;
use rune::{Key, KeyEvent, Mods, Runtime};
use serde::{Deserialize, Serialize};

use super::Desk;
use target::Target;

mod accessory;
mod target;
pub(in crate::desk) use accessory::soft as accessory;
pub(crate) use accessory::{IDLE_FIELD_FOCUS, done, editing, field_focused};
pub(super) use target::Field;

/// Rune reports autocomplete editors as combo boxes. Only an app-owned
/// field admitted by `Field::resolve` can receive native text.
pub(super) fn editor_candidate(element: &rune::ElementInfo) -> bool {
    matches!(element.role, "textbox" | "combobox")
}

/// A key under Rune's own phone host, where no [`Bridge`] sits in front of
/// the desk: the key bar's latches hold for it as they do on iOS.
pub(crate) fn hosted_key(d: &mut Desk, event: &KeyEvent, tx: &mut rune::Tx) -> bool {
    if !accessory::held(d) || event.mods.cmd || matches!(event.key, Key::Modifier { .. }) {
        return d.key(event, tx);
    }
    match &event.key {
        Key::Text(text) => accessory::text(d, text.clone(), tx),
        _ => accessory::key(d, event, tx),
    }
    true
}

/// What the input method sent under Rune's own phone host: a soft keyboard
/// commits even plain letters as text, so ⌃ then C arrives here.
pub(crate) fn hosted_ime(d: &mut Desk, event: &rune::Ime, tx: &mut rune::Tx) -> bool {
    match event {
        rune::Ime::Commit(text) if accessory::held(d) && !d.focus_takes_ime(tx) => {
            accessory::text(d, text.clone(), tx);
            true
        }
        _ => d.runtime_ime(event, tx),
    }
}

/// Whether a feature-owned text field (not a permission-only dock) currently
/// holds editing focus.
pub(crate) fn feature_field_focused(d: &Desk) -> bool {
    accessory::feature_field_focused(d)
}

/// Blur any focused feature-owned text field (preserving committed drafts and
/// leaving the terminal's remembered keyboard preference untouched).
pub(crate) fn blur_feature_field(d: &mut Desk, tx: &mut rune::Tx) {
    accessory::blur_feature_field(d, tx);
}

/// Whether a feature-owned field may bind native input right now (no
/// higher-priority sheet, confirmation bar, or search modal owns the window).
pub(crate) fn feature_input_allowed(d: &Desk) -> bool {
    matches!(d.modal(), None | Some(super::input::Modal::FeatureField))
}

/// Whether the live `Client` is present, non-terminal, and still matches
/// Desk's observed connection epoch and `HELLO` server incarnation (used by
/// synchronous feature input before `Desk::poll` drains reconnects).
pub(crate) fn live_client_current(d: &Desk) -> bool {
    let Some(client) = d.connection.client.as_ref() else {
        return false;
    };
    let (live_status, live_epoch, live_server) = client.with_control(|control| {
        (
            control.status(),
            control.connection_epoch(),
            control.server().map(|info| info.id.clone()),
        )
    });
    if live_status.is_terminal() || d.connection.status.is_terminal() {
        return false;
    }
    if live_epoch != d.connection.epoch {
        return false;
    }
    d.connection
        .view_server
        .as_deref()
        .is_none_or(|held| live_server.as_deref().is_none_or(|cur| held == cur))
}

/// Stable connection tuple identifying the active phux server incarnation,
/// including the live client's runtime epoch and `HELLO` identity so
/// synchronous native input invalidates before `Desk::poll`.
pub(crate) fn connection_key(d: &Desk) -> String {
    d.connection.client.as_ref().map_or_else(
        || {
            format!(
                "{}:{}:{}:none",
                d.link.server,
                d.connection.namespace(),
                d.connection.epoch,
            )
        },
        |client| {
            client.with_control(|control| {
                format!(
                    "{}:{}:{}:{:?}:{}:{:?}",
                    d.link.server,
                    d.connection.namespace(),
                    d.connection.epoch,
                    std::sync::Arc::as_ptr(client),
                    control.connection_epoch(),
                    control.server().map(|server| &server.id),
                )
            })
        },
    )
}
#[cfg(test)]
mod key_tests;
#[cfg(test)]
mod tests;
mod unicode;

#[derive(Clone, Serialize, PartialEq, Debug)]
pub struct Snapshot {
    pub token: u64,
    pub revision: u64,
    pub kind: &'static str,
    pub label: Option<&'static str>,
    pub text: String,
    pub anchor: usize,
    pub focus: usize,
    pub multiline: bool,
    pub option_as_meta: bool,
    pub wanted: bool,
    pub caret: Option<[f32; 4]>,
}

#[derive(Deserialize, Debug)]
pub struct Operation {
    pub token: u64,
    pub revision: u64,
    #[serde(flatten)]
    pub action: Action,
}

#[derive(Deserialize, Debug)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Action {
    Replace {
        expected: String,
        text: String,
        anchor: usize,
        focus: usize,
    },
    Preedit {
        text: String,
        anchor: usize,
        focus: usize,
    },
    Selection {
        anchor: usize,
        focus: usize,
    },
    Cancel,
    Dismiss,
    Copy,
    SelectAll,
    Text {
        text: String,
    },
    Paste {
        text: String,
    },
    Key {
        name: String,
        #[serde(default)]
        ctrl: bool,
        #[serde(default)]
        alt: bool,
        #[serde(default)]
        shift: bool,
        #[serde(default)]
        command: bool,
    },
}

#[derive(Default, Debug)]
pub struct Bridge {
    target: Option<Target>,
    previous: Option<Snapshot>,
    token: u64,
    revision: u64,
}

impl Bridge {
    /// Retire only transient composition when the responder's owner changes.
    /// Direct app-model preedit is not tracked by Rune's queued IME hook.
    pub fn reconcile(&self, rt: &mut Runtime<Desk>) -> bool {
        let closed_composer = rt.state.composer_needs_close();
        if closed_composer {
            rt.update(|d, _| d.retire_composer());
        }
        // Share the window's element snapshot until a focus or draft update
        // invalidates it. A second walk clones the entire visible timeline.
        let mut elements = rt.elements();
        let fields_changed = accessory::reconcile_fields(rt, &mut elements);
        let changed = self.target != target::resolve_with(&rt.state, || elements);
        if changed {
            self.cancel_preedit(rt);
        }
        closed_composer || fields_changed || changed
    }

    pub fn cancel_preedit(&self, rt: &mut Runtime<Desk>) {
        rt.update(|d, tx| {
            if let Some(Target::Field(field, _)) = &self.target {
                field.cancel_composition(d);
            }
            d.connection.preedit = None;
            d.phone.release();
            tx.instant();
        });
    }

    pub fn retire(&mut self) {
        self.target = None;
        self.previous = None;
        self.token += 1;
    }

    pub fn snapshot(&mut self, rt: &Runtime<Desk>) -> Snapshot {
        self.snapshot_ref(rt).clone()
    }

    /// Borrow the revision baseline for synchronous validation or serialization.
    pub fn snapshot_ref(&mut self, rt: &Runtime<Desk>) -> &Snapshot {
        let target = target::resolve(rt);
        if target != self.target {
            self.token += 1;
            self.revision = 0;
            self.previous = None;
            self.target = target;
        }
        let (kind, field) = match &self.target {
            Some(Target::Field(field, _)) => ("field", Some(field)),
            Some(Target::Terminal(_)) => ("terminal", None),
            Some(Target::Control(_)) => ("control", None),
            None => ("none", None),
        };
        let edit = field.and_then(|field| field.edit(&rt.state));
        let text = edit.map_or_else(String::new, |e| e.text.clone());
        let anchor = edit.map_or(0, |e| e.text[..e.anchor].encode_utf16().count());
        let focus = edit.map_or(0, |e| e.text[..e.focus].encode_utf16().count());
        if self
            .previous
            .as_ref()
            .is_some_and(|p| p.text != text || p.anchor != anchor || p.focus != focus)
        {
            self.revision += 1;
        }
        let wanted =
            self.target.is_some() && (kind == "field" || rt.state.phone_keyboard_visible());
        self.previous.insert(Snapshot {
            token: self.token,
            revision: self.revision,
            kind,
            label: field.and_then(target::Field::label),
            text,
            anchor,
            focus,
            multiline: field.is_some_and(target::Field::multiline),
            // iOS can't tell the Option keys apart: either side asks for Meta.
            option_as_meta: rt.state.settings.option_as_meta != OptionAsMeta::Off,
            wanted,
            caret: if kind == "terminal" {
                terminal_caret(&rt.state)
            } else {
                rt.ime_area
            },
        })
    }

    pub fn apply(&mut self, rt: &mut Runtime<Desk>, operation: Operation) -> Result<bool, String> {
        self.reconcile(rt);
        let snapshot = self.snapshot_ref(rt);
        if operation.token != snapshot.token || operation.revision != snapshot.revision {
            return Ok(false);
        }
        let Some(target) = &self.target else {
            return Ok(false);
        };
        if matches!(operation.action, Action::Dismiss) {
            dismiss(rt, target);
            self.retire();
            return Ok(true);
        }
        let accepted = Self::dispatch(rt, target, operation.action)?;
        self.snapshot_ref(rt);
        Ok(accepted)
    }

    fn dispatch(rt: &mut Runtime<Desk>, target: &Target, action: Action) -> Result<bool, String> {
        if let Action::Key {
            name,
            ctrl,
            alt,
            shift,
            command,
        } = action
        {
            let event = event(&name, ctrl, alt, shift, command)?;
            rt.update(|d, tx| match target {
                Target::Field(field, _) => {
                    field.key(d, &event, tx);
                    tx.instant();
                }
                Target::Terminal(_) => accessory::key(d, &event, tx),
                Target::Control(_) => {
                    d.key(&event, tx);
                }
            });
            return Ok(true);
        }
        match target {
            Target::Field(field, _) => Self::field(rt, field, action),
            Target::Terminal(_) => Ok(Self::terminal(rt, action)),
            Target::Control(_) => Ok(false),
        }
    }

    fn field(
        rt: &mut Runtime<Desk>,
        field: &target::Field,
        action: Action,
    ) -> Result<bool, String> {
        let Some(original) = field.edit(&rt.state) else {
            return Ok(false);
        };
        let mut edited = original.clone();
        unicode::edit(&mut edited, action)?;
        let changed = edited.text != original.text;
        rt.update(|d, tx| {
            let Some(model) = field.edit_mut(d) else {
                return;
            };
            *model = edited;
            if changed {
                field.changed(d, tx);
            }
            tx.instant();
        });
        Ok(true)
    }

    fn terminal(rt: &mut Runtime<Desk>, action: Action) -> bool {
        match action {
            Action::Copy => rt.update(super::Desk::copy),
            Action::SelectAll => rt.update(super::Desk::select_all),
            Action::Text { text } => {
                rt.update(|d, tx| {
                    accessory::text(d, text, tx);
                });
            }
            Action::Preedit { text, .. } => {
                rt.update(|d, _| {
                    d.ime(&rune::Ime::Preedit(text, None, Vec::new()));
                });
            }
            Action::Cancel => rt.update(|d, _| d.connection.preedit = None),
            Action::Paste { text } => rt.update(|d, _| {
                #[cfg(feature = "line2")]
                if let Some(place) = d.place_of_server() {
                    return d.paste_into_place(place, &text);
                }
                if let Some(id) = d.shown_resource().cloned() {
                    d.paste(&id, &text);
                }
            }),
            _ => return false,
        }
        true
    }
}

fn terminal_caret(d: &Desk) -> Option<[f32; 4]> {
    let shown = d.connection.shown.as_ref()?;
    let origin = d.connection.origins.get(&shown.resource)?;
    let frame = d.connection.client.as_ref()?.acquire_view(shown.view?)?;
    let metrics = d.metrics();
    Some([
        origin[0] + f32::from(frame.cursor.col) * metrics.cell_w,
        origin[1] + f32::from(frame.cursor.row) * metrics.cell_h,
        metrics.cell_w,
        metrics.cell_h,
    ])
}

fn dismiss(rt: &mut Runtime<Desk>, target: &Target) {
    rt.update(|d, tx| {
        d.connection.preedit = None;
        if let Target::Field(field, _) = target {
            if matches!(field, target::Field::Composer(_)) {
                d.close_composer(tx);
                let phone = &mut d.phone;
                phone.keyboard = false;
                phone.release();
                return;
            }
            field.cancel_composition(d);
            if let Some(edit) = field.edit_mut(d) {
                edit.focused = false;
            }
            if d.native.is_some() && d.modal().is_some() {
                tx.focus(IDLE_FIELD_FOCUS, false);
                return;
            }
        }
        // Dismissing a field's keyboard says nothing about the terminal's.
        if matches!(target, Target::Terminal(_)) {
            d.phone.keyboard = false;
            d.phone.release();
        }
        tx.blur();
    });
}

#[expect(
    clippy::fn_params_excessive_bools,
    reason = "one flag per modifier key, as the native host sends them"
)]
fn event(
    name: &str,
    ctrl: bool,
    alt: bool,
    shift: bool,
    command: bool,
) -> Result<KeyEvent, String> {
    let key = match name {
        "Enter" => Key::Enter,
        "Backspace" => Key::Backspace,
        "Delete" => Key::Delete,
        "Escape" => Key::Escape,
        "Tab" => Key::Tab,
        "Up" => Key::Up,
        "Down" => Key::Down,
        "Left" => Key::Left,
        "Right" => Key::Right,
        "Home" => Key::Home,
        "End" => Key::End,
        "PageUp" => Key::PageUp,
        "PageDown" => Key::PageDown,
        "F1" | "F2" | "F3" | "F4" | "F5" | "F6" | "F7" | "F8" | "F9" | "F10" | "F11" | "F12" => {
            Key::Function(name[1..].parse().map_err(|_| "Unknown native key.")?)
        }
        s if s.chars().count() == 1 && command => {
            Key::Command(s.chars().next().ok_or("Missing key")?)
        }
        s if s.chars().count() == 1 => Key::Text(s.to_owned()),
        _ => return Err("Unknown native key.".into()),
    };
    Ok(KeyEvent {
        key,
        mods: Mods {
            ctrl,
            alt,
            shift,
            cmd: command,
            logo: command,
        },
    })
}
