//! `rex.ui.pick` and `rex.ui.input` as the window's own picker sheet, in
//! the extension prompt's shape. Every callback names its question's
//! serial, so a retired sheet can neither answer nor cancel a newer one.

use std::collections::BTreeSet;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use phux_lua::{Answer, PickItem, Prompt};
use rune::{El, Key, KeyEvent, col, row, text, text_input};

use crate::desk::Desk;
use crate::ui::tokens::{SheetWidth, Tier};
use crate::ui::{CloseAt, Cover, Paint, Tokens, close_button};

/// A question on screen, and where its answer goes.
pub(crate) struct Asking {
    serial: u64,
    prompt: Prompt,
    pub(super) edit: rune::TextEdit,
    selected: usize,
    /// With `multiple`, the ids ticked.
    ticked: BTreeSet<String>,
    reply: Sender<Answer>,
    deadline: Instant,
}

impl Asking {
    fn title(&self) -> &str {
        let (Prompt::Input(text) | Prompt::Pick { text, .. }) = &self.prompt;
        &text.title
    }

    fn items(&self) -> Option<&[PickItem]> {
        match &self.prompt {
            Prompt::Pick { items, .. } => Some(items),
            Prompt::Input(_) => None,
        }
    }

    const fn multiple(&self) -> bool {
        matches!(self.prompt, Prompt::Pick { multiple: true, .. })
    }

    /// The items the typed text matches, in order.
    fn hits(&self) -> Vec<&PickItem> {
        let query = self.edit.text.to_lowercase();
        let matches = |item: &&PickItem| {
            let words = [
                Some(&item.title),
                item.subtitle.as_ref(),
                item.detail.as_ref(),
            ];
            words
                .into_iter()
                .flatten()
                .any(|word| word.to_lowercase().contains(&query))
        };
        self.items().into_iter().flatten().filter(matches).collect()
    }

    fn highlighted(&self) -> Option<String> {
        self.hits().get(self.selected).map(|item| item.id.clone())
    }

    /// The answer Enter gives, or `None` while there is none to give.
    fn answer(&self, picked: Option<String>) -> Option<Answer> {
        let Prompt::Pick { allow_other, .. } = &self.prompt else {
            return Some(Answer::Text(self.edit.text.clone()));
        };
        if self.multiple() {
            let ids = self.ticked_or(picked);
            return (!ids.is_empty()).then_some(Answer::Ids(ids));
        }
        match picked.or_else(|| self.highlighted()) {
            Some(id) => Some(Answer::Id(id)),
            None if *allow_other && !self.edit.text.is_empty() => {
                Some(Answer::Other(self.edit.text.clone()))
            }
            None => None,
        }
    }

    /// The ticked ids in the list's order; none ticked is the highlighted one.
    fn ticked_or(&self, picked: Option<String>) -> Vec<String> {
        let ids: Vec<String> = (self.items().into_iter().flatten())
            .filter(|item| self.ticked.contains(&item.id))
            .map(|item| item.id.clone())
            .collect();
        if ids.is_empty() {
            return picked.or_else(|| self.highlighted()).into_iter().collect();
        }
        ids
    }
}

pub(super) const fn shown(desk: &Desk) -> bool {
    desk.features.lua.asking.is_some()
}

/// How long a question stays: its own timeout, within a day.
fn timeout(prompt: &Prompt) -> Duration {
    let (Prompt::Input(text) | Prompt::Pick { text, .. }) = prompt;
    Duration::try_from_secs_f64(text.timeout)
        .unwrap_or(Duration::from_secs(3600))
        .min(Duration::from_hours(24))
}

/// Put `prompt` on screen; one already there answers this one `busy`.
pub(super) fn ask(desk: &mut Desk, prompt: Prompt, reply: Sender<Answer>) {
    let lua = &mut desk.features.lua;
    if lua.asking.is_some() {
        let _ = reply.send(Answer::none("busy"));
        return;
    }
    lua.serial += 1;
    let (Prompt::Input(text) | Prompt::Pick { text, .. }) = &prompt;
    let mut edit = rune::TextEdit::new(text.value.clone().unwrap_or_default());
    edit.focused = true;
    let ticked = match &prompt {
        Prompt::Pick { items, .. } => (items.iter())
            .filter(|item| item.selected)
            .map(|item| item.id.clone())
            .collect(),
        Prompt::Input(_) => BTreeSet::new(),
    };
    lua.asking = Some(Asking {
        serial: lua.serial,
        deadline: Instant::now() + timeout(&prompt),
        prompt,
        edit,
        selected: 0,
        ticked,
        reply,
    });
}

/// A question past its timeout leaves: the worker answered it `timeout`.
pub(super) fn expire(desk: &mut Desk) -> bool {
    let lua = &mut desk.features.lua;
    let due = lua
        .asking
        .as_ref()
        .is_some_and(|a| a.deadline <= Instant::now());
    if due {
        lua.asking = None;
    }
    due
}

fn owns(desk: &Desk, serial: u64) -> bool {
    desk.features
        .lua
        .asking
        .as_ref()
        .is_some_and(|a| a.serial == serial)
}

fn answer(desk: &mut Desk, serial: u64, picked: Option<String>) {
    if !owns(desk, serial) {
        return;
    }
    let Some(answer) = desk
        .features
        .lua
        .asking
        .as_ref()
        .and_then(|a| a.answer(picked))
    else {
        return;
    };
    if let Some(asking) = desk.features.lua.asking.take() {
        let _ = asking.reply.send(answer);
    }
}

fn cancel(desk: &mut Desk, serial: u64) {
    if !owns(desk, serial) {
        return;
    }
    if let Some(asking) = desk.features.lua.asking.take() {
        let _ = asking.reply.send(Answer::none("cancelled"));
    }
}

fn toggle(asking: &mut Asking, id: String) {
    if !asking.ticked.remove(&id) {
        asking.ticked.insert(id);
    }
}

/// A key while the sheet is open. True when taken.
pub(super) fn key(desk: &mut Desk, event: &KeyEvent) -> bool {
    let Some(serial) = desk.features.lua.asking.as_ref().map(|a| a.serial) else {
        return false;
    };
    match event.key {
        Key::Escape => cancel(desk, serial),
        Key::Enter => answer(desk, serial, None),
        _ => {
            let asking = desk.features.lua.asking.as_mut();
            return asking.is_some_and(|asking| navigate(asking, &event.key));
        }
    }
    true
}

/// Moving the highlight, and ticking with `multiple`. True when taken.
fn navigate(asking: &mut Asking, key: &Key) -> bool {
    match key {
        Key::Down => {
            let last = asking.hits().len().saturating_sub(1);
            asking.selected = (asking.selected + 1).min(last);
        }
        Key::Up => asking.selected = asking.selected.saturating_sub(1),
        Key::Tab if asking.multiple() => {
            if let Some(id) = asking.highlighted() {
                toggle(asking, id);
            }
        }
        _ => return false,
    }
    true
}

fn field(asking: &Asking, t: &Tokens) -> El {
    let serial = asking.serial;
    let (Prompt::Input(prompt) | Prompt::Pick { text: prompt, .. }) = &asking.prompt;
    let label = if asking.items().is_some() {
        "Search Lua choices"
    } else {
        "Lua input"
    };
    let field = text_input(&asking.edit, t.ty.body)
        .key("lua-query")
        .label(label)
        .single_line()
        .autofocus()
        .placeholder(
            prompt.placeholder.clone().unwrap_or_default(),
            t.roles.text.dim.paint(),
        );
    field
        .w_full()
        .color(t.roles.text.text.paint())
        .on_edit(move |d: &mut Desk| {
            let lua = &mut d.features.lua;
            match lua.asking.as_mut().filter(|a| a.serial == serial) {
                Some(asking) => &mut asking.edit,
                None => &mut lua.retired_edit,
            }
        })
        .on_input_key(move |d: &mut Desk, event, _| !owns(d, serial) || key(d, event))
        .on_input_change(move |d: &mut Desk, _| {
            if let Some(asking) = d
                .features
                .lua
                .asking
                .as_mut()
                .filter(|a| a.serial == serial)
            {
                asking.selected = 0;
            }
        })
        .on_submit(move |d: &mut Desk, _| answer(d, serial, None))
}

fn choice(asking: &Asking, item: &PickItem, index: usize, t: &Tokens) -> El {
    let serial = asking.serial;
    let id = item.id.clone();
    let mark = if asking.ticked.contains(&item.id) {
        "✓ "
    } else {
        ""
    };
    let quiet = [item.subtitle.as_deref(), item.detail.as_deref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
    let face = col()
        .key(format!("lua-choice-{index}"))
        .w_full()
        .padding(t.space.s2)
        .role("option")
        .label(item.title.clone())
        .focusable(true)
        .focus_selected(index == asking.selected)
        .child(
            text(format!("{mark}{}", item.title))
                .font(t.ty.label)
                .color(t.roles.text.text.paint()),
        )
        .children((!quiet.is_empty()).then(|| {
            text(quiet)
                .font(t.ty.caption)
                .color(t.roles.text.dim.paint())
        }));
    let face = if index == asking.selected {
        crate::ui::lifted(face, t)
    } else {
        face
    };
    let multiple = asking.multiple();
    t.kit.interactive(face).on_press(move |d: &mut Desk| {
        if !multiple {
            return answer(d, serial, Some(id.clone()));
        }
        if let Some(asking) = d
            .features
            .lua
            .asking
            .as_mut()
            .filter(|a| a.serial == serial)
        {
            toggle(asking, id.clone());
        }
    })
}

fn confirm(asking: &Asking, t: &Tokens) -> El {
    let serial = asking.serial;
    let (Prompt::Input(prompt) | Prompt::Pick { text: prompt, .. }) = &asking.prompt;
    let label = prompt
        .confirm
        .clone()
        .unwrap_or_else(|| "Submit".to_owned());
    rune_kit::Button::new(label)
        .on_press(move |d: &mut Desk| answer(d, serial, None))
        .build(&t.kit)
        .key("lua-submit")
}

pub(super) fn sheet(desk: &Desk, t: &Tokens) -> Option<El> {
    let asking = desk.features.lua.asking.as_ref()?;
    let rows =
        (asking.hits().into_iter().enumerate()).map(|(index, item)| choice(asking, item, index, t));
    let submits = asking.items().is_none() || asking.multiple();
    let body = col()
        .w_full()
        .gap(t.space.s2)
        .child(field(asking, t))
        .child(
            col()
                .key("lua-choices")
                .role("listbox")
                .w_full()
                .max_h(crate::ui::tokens::layout::PLUGIN_UI.panel)
                .scroll(rune::ScrollSpec {
                    stick_bottom: false,
                })
                .children(rows),
        )
        .children(submits.then(|| confirm(asking, t)));
    Some(frame(asking, body, t))
}

const fn hint(asking: &Asking) -> &'static str {
    if asking.multiple() {
        "Tab to tick · Enter to choose · Escape to cancel"
    } else {
        "Enter to choose · Escape to cancel"
    }
}

fn frame(asking: &Asking, body: El, t: &Tokens) -> El {
    let serial = asking.serial;
    let header = row()
        .w_full()
        .items_center()
        .gap(t.space.s2)
        .child(
            text(asking.title().to_owned())
                .font(t.ty.title)
                .color(t.roles.text.text.paint())
                .grow(1.0)
                .wrap()
                .role("heading")
                .level(2),
        )
        .child(close_button(
            "lua-close",
            "Cancel Lua prompt",
            CloseAt::Card,
            t,
            move |d| cancel(d, serial),
        ));
    let panel = col()
        .key("lua-dialogue")
        .w_full()
        .max_w(SheetWidth::Compact.max())
        .padding(t.space.sheet_pad)
        .gap(t.space.s3)
        .radius(t.radius.lg)
        .fill(t.roles.layer.overlay.paint())
        .transition(t.enter())
        .child(header)
        .child(body)
        .child(
            text(hint(asking))
                .font(t.ty.caption)
                .color(t.roles.text.dim.paint()),
        );
    let panel = t.elevate_panel(panel, Tier::Overlay);
    t.frosted_scrim(col().cover().center().padding(t.space.sheet_pad))
        .fill(t.roles.layer.scrim.paint())
        .label(asking.title().to_owned())
        .modal(true, move |d: &mut Desk| cancel(d, serial))
        .child(panel)
}

#[cfg(test)]
mod tests {
    use super::*;
    use phux_lua::PromptText;

    fn asking(query: &str) -> Asking {
        let (reply, _rx) = std::sync::mpsc::channel();
        Asking {
            serial: 1,
            prompt: Prompt::Pick {
                text: PromptText {
                    title: "Pick".into(),
                    placeholder: None,
                    value: None,
                    confirm: None,
                    timeout: 300.0,
                },
                items: vec![
                    PickItem {
                        id: "a".into(),
                        title: "Alpha".into(),
                        subtitle: None,
                        icon: None,
                        detail: None,
                        selected: true,
                    },
                    PickItem {
                        id: "b".into(),
                        title: "Kiwi".into(),
                        subtitle: None,
                        icon: None,
                        detail: None,
                        selected: false,
                    },
                ],
                multiple: true,
                allow_other: false,
            },
            edit: rune::TextEdit::new(query),
            selected: 0,
            ticked: BTreeSet::new(),
            reply,
            deadline: Instant::now() + Duration::from_secs(300),
        }
    }

    #[test]
    fn unmatched_multiple_waits_for_a_choice() {
        let mut asking = asking("kiz");
        assert_eq!(asking.answer(None), None);
        asking.edit = rune::TextEdit::new("ki");
        assert_eq!(asking.answer(None), Some(Answer::Ids(vec!["b".into()])));
    }

    #[test]
    fn unmatched_multiple_still_returns_hidden_ticks() {
        let mut asking = asking("peach");
        asking.ticked.insert("a".into());
        assert_eq!(asking.answer(None), Some(Answer::Ids(vec!["a".into()])));
    }
}
