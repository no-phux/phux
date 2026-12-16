//! Lua's multi-select and free-text answers over the standard terminal list.

use phux_lua::{Answer, PickItem, PromptText};
use phux_protocol::input::key::{KeyAction, KeyEvent, PhysicalKey};
use phux_protocol::input::mouse::MouseEvent;
use ratatui::{buffer::Buffer, layout::Rect};

use super::{answer_action, answer_question};
use crate::render::overlay::{OverlayCommand, RenderOverlay, SelectItem, SelectList};
use crate::render::{ChromeBreakpoints, Theme};

pub(crate) struct Picker {
    list: SelectList,
    question: u64,
    multiple: bool,
}

fn pick_row(question: u64, item: PickItem, multiple: bool) -> SelectItem {
    let mut row = SelectItem::new(item.title, answer_action(question, Some(item.id)));
    row.checked = multiple.then_some(item.selected);
    // Keep the subtitle searchable when the right-hand detail occupies its column.
    if let Some(detail) = item.detail {
        row.secondary = Some(detail);
        row.keywords = item.subtitle;
    } else {
        row.secondary = item.subtitle;
    }
    row
}

impl Picker {
    pub(crate) fn new(
        question: u64,
        text: PromptText,
        items: Vec<PickItem>,
        multiple: bool,
        allow_other: bool,
        theme: &Theme,
    ) -> Self {
        let rows = items
            .into_iter()
            .map(|item| pick_row(question, item, multiple))
            .collect();
        let mut list = SelectList::new(text.title, rows, theme).without_vi_navigation();
        list.allow_other = allow_other;
        if let Some(hint) = text.placeholder {
            list = list.with_placeholder(hint);
        }
        if let Some(query) = text.value {
            list = list.with_query(&query);
        }
        if multiple || allow_other || text.confirm.is_some() {
            let toggle = if multiple { "Tab toggle · " } else { "" };
            let submit = text.confirm.as_deref().unwrap_or("submit");
            list = list.with_key_legend(format!("↑↓ move · {toggle}⏎ {submit} · Esc"));
        }
        Self {
            list,
            question,
            multiple,
        }
    }

    fn finish(&self, command: OverlayCommand, enter: bool) -> OverlayCommand {
        let picked = match &command {
            OverlayCommand::Commit(action) => {
                action.args.get("input").and_then(toml::Value::as_str)
            }
            OverlayCommand::Stay if enter => None,
            _ => return command,
        };
        let answer = if self.multiple {
            let mut ids: Vec<_> = self
                .list
                .checked_actions()
                .filter_map(|action| action.args.get("input")?.as_str().map(str::to_owned))
                .collect();
            if ids.is_empty() {
                let Some(picked) = picked else {
                    return command;
                };
                ids.push(picked.to_owned());
            }
            Answer::Ids(ids)
        } else if self.list.allow_other && picked.is_none() && !self.list.query().is_empty() {
            Answer::Other(self.list.query().to_owned())
        } else {
            return command;
        };
        answer_question(self.question, answer);
        OverlayCommand::Dismiss
    }
}

impl RenderOverlay for Picker {
    fn render(&self, area: Rect, buf: &mut Buffer) {
        self.list.render(area, buf);
    }

    fn handle_key(&mut self, key: &KeyEvent) -> OverlayCommand {
        if key.action != KeyAction::Press {
            return OverlayCommand::Stay;
        }
        if self.multiple && key.key == PhysicalKey::Tab {
            self.list.toggle_check();
            return OverlayCommand::Stay;
        }
        let command = self.list.handle_key(key);
        self.finish(
            command,
            matches!(key.key, PhysicalKey::Enter | PhysicalKey::NumpadEnter),
        )
    }

    fn handle_mouse(&mut self, mouse: &MouseEvent) -> OverlayCommand {
        let command = self.list.handle_mouse(mouse);
        self.finish(command, false)
    }

    fn handle_paste(&mut self, text: &str) {
        self.list.handle_paste(text);
    }

    fn bounds(&self, area: Rect) -> Option<Rect> {
        self.list.bounds(area)
    }

    fn set_breakpoints(&mut self, bp: ChromeBreakpoints) {
        self.list.set_breakpoints(bp);
    }

    fn on_viewport_resize(&mut self, pane_cols: u16, pane_rows: u16) {
        self.list.on_viewport_resize(pane_cols, pane_rows);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{press_text, rendered};
    use std::sync::mpsc::{Receiver, channel};

    fn picker(multiple: bool, selected: bool, query: Option<&str>) -> (Picker, Receiver<Answer>) {
        let (tx, rx) = channel();
        let items = ["alpha", "kiwi"].map(|name| PickItem {
            id: format!("id-{name}"),
            title: name.into(),
            subtitle: (name == "kiwi").then(|| "green".into()),
            detail: Some("2kg".into()),
            icon: None,
            selected: selected && name == "alpha",
        });
        let picker = Picker::new(
            super::super::ask(tx),
            PromptText {
                title: "Pick".into(),
                placeholder: Some("Fruit name".into()),
                value: query.map(str::to_owned),
                confirm: Some("Collect".into()),
                timeout: 300.0,
            },
            items.into(),
            multiple,
            !multiple,
            &Theme::default(),
        );
        (picker, rx)
    }

    fn submit(picker: &mut Picker) {
        assert_eq!(
            picker.handle_key(&press_text(PhysicalKey::Enter, None)),
            OverlayCommand::Dismiss
        );
    }

    #[test]
    fn tab_toggles_filtered_choice_without_losing_initial_checks() {
        let (mut picker, rx) = picker(true, true, None);
        picker.handle_key(&press_text(PhysicalKey::K, Some("k")));
        assert_eq!(picker.list.query(), "k");
        picker.handle_key(&press_text(PhysicalKey::Tab, None));
        submit(&mut picker);
        assert_eq!(
            rx.try_recv(),
            Ok(Answer::Ids(vec!["id-alpha".into(), "id-kiwi".into()]))
        );
    }

    #[test]
    fn unticked_multiple_still_returns_a_list() {
        let (mut picker, rx) = picker(true, false, None);
        submit(&mut picker);
        assert_eq!(rx.try_recv(), Ok(Answer::Ids(vec!["id-alpha".into()])));
    }

    #[test]
    fn unmatched_multiple_waits_for_a_choice() {
        let (mut picker, rx) = picker(true, false, None);
        picker.handle_paste("kiz");
        assert_eq!(
            picker.handle_key(&press_text(PhysicalKey::Enter, None)),
            OverlayCommand::Stay
        );
        assert_eq!(rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty));
        picker.handle_key(&press_text(PhysicalKey::Backspace, None));
        submit(&mut picker);
        assert_eq!(rx.try_recv(), Ok(Answer::Ids(vec!["id-kiwi".into()])));
    }

    #[test]
    fn unmatched_multiple_still_submits_hidden_checks() {
        let (mut picker, rx) = picker(true, true, Some("peach"));
        submit(&mut picker);
        assert_eq!(rx.try_recv(), Ok(Answer::Ids(vec!["id-alpha".into()])));
    }

    #[test]
    fn initial_query_selects_by_subtitle_even_when_detail_is_shown() {
        let (mut picker, rx) = picker(true, false, Some("green"));
        let screen = rendered(&picker, 80, 24);
        assert!(
            screen.contains("kiwi") && screen.contains("2kg"),
            "{screen}"
        );
        assert!(!screen.contains("alpha"), "{screen}");
        submit(&mut picker);
        assert_eq!(rx.try_recv(), Ok(Answer::Ids(vec!["id-kiwi".into()])));
    }

    #[test]
    fn unmatched_query_is_an_other_answer() {
        let (mut picker, rx) = picker(false, false, None);
        let screen = rendered(&picker, 80, 24);
        assert!(
            screen.contains("Fruit name") && screen.contains("Collect"),
            "{screen}"
        );
        picker.handle_paste("peach");
        assert!(rendered(&picker, 80, 24).contains("Enter to use typed text"));
        submit(&mut picker);
        assert_eq!(rx.try_recv(), Ok(Answer::Other("peach".into())));
    }
}
