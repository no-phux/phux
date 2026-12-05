//! Native searchable pick/input adapters. Commits stay on this private channel;
//! no forgeable dispatcher action names or process-global question registry.
use crate::render::overlay::{
    OverlayCommand, PromptOverlay, RenderOverlay, SelectItem, SelectList,
};
use crate::render::{ChromeBreakpoints, Theme};
use phux_plugin::wire::{Effect, EffectResult, EffectValue};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Clone, Default)]
pub(in crate::attach) struct Answer {
    result: Rc<RefCell<Option<EffectResult>>>,
    retired: Rc<Cell<bool>>,
}
impl Answer {
    pub(in crate::attach) fn take(&self) -> Option<EffectResult> {
        self.result.borrow_mut().take()
    }
    pub(in crate::attach) fn retire(&self) {
        self.retired.set(true);
    }
    fn set(&self, result: EffectResult) {
        if !self.retired.get() && self.result.borrow().is_none() {
            *self.result.borrow_mut() = Some(result);
        }
    }
}

pub(in crate::attach) fn overlay(
    effect: &Effect,
    theme: &Theme,
) -> Option<(Box<dyn RenderOverlay>, Answer)> {
    let (inner, input): (Box<dyn RenderOverlay>, bool) = match effect {
        Effect::Input { title, initial } => (
            Box::new(
                PromptOverlay::new(
                    &display_text(title, 256),
                    "",
                    "value",
                    &display_text(initial, 32768),
                    theme,
                )
                .allowing_empty(),
            ),
            true,
        ),
        Effect::Pick { title, items } => {
            let rows = items
                .iter()
                .map(|item| {
                    let args = std::collections::BTreeMap::from([(
                        "value".into(),
                        toml::Value::String(item.id.clone()),
                    )]);
                    SelectItem::new(
                        display_text(&item.label, 1024),
                        crate::attach::resolved("", args),
                    )
                    .secondary(display_text(&item.detail, 1024))
                })
                .collect();
            (
                Box::new(
                    SelectList::new(display_text(title, 256), rows, theme).without_vi_navigation(),
                ),
                false,
            )
        }
        _ => return None,
    };
    let answer = Answer::default();
    Some((
        Box::new(Dialog {
            inner,
            answer: answer.clone(),
            input,
        }),
        answer,
    ))
}

pub(in crate::attach) fn display_text(value: &str, limit: usize) -> String {
    value
        .chars()
        .take(limit)
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect()
}

struct Dialog {
    inner: Box<dyn RenderOverlay>,
    answer: Answer,
    input: bool,
}
impl Dialog {
    fn settle(&self, command: OverlayCommand) -> OverlayCommand {
        if let OverlayCommand::Commit(action) = command {
            let value = action
                .args
                .get("value")
                .and_then(toml::Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let value = if self.input {
                EffectValue::Input { text: value }
            } else {
                EffectValue::Pick { id: value }
            };
            self.answer.set(super::success(value));
            OverlayCommand::Dismiss
        } else {
            command
        }
    }
}
impl Drop for Dialog {
    fn drop(&mut self) {
        self.answer.set(EffectResult::Cancelled {
            reason: "dialog dismissed".into(),
        });
    }
}
impl RenderOverlay for Dialog {
    fn render(&self, area: ratatui::layout::Rect, buf: &mut ratatui::buffer::Buffer) {
        self.inner.render(area, buf);
    }
    fn handle_key(&mut self, key: &phux_protocol::input::key::KeyEvent) -> OverlayCommand {
        let command = self.inner.handle_key(key);
        self.settle(command)
    }
    fn handle_mouse(&mut self, mouse: &phux_protocol::input::mouse::MouseEvent) -> OverlayCommand {
        let command = self.inner.handle_mouse(mouse);
        self.settle(command)
    }
    fn handle_paste(&mut self, text: &str) {
        self.inner.handle_paste(text);
    }
    fn bounds(&self, area: ratatui::layout::Rect) -> Option<ratatui::layout::Rect> {
        self.inner.bounds(area)
    }
    fn set_breakpoints(&mut self, bp: ChromeBreakpoints) {
        self.inner.set_breakpoints(bp);
    }
    fn set_theme(&mut self, theme: &Theme) {
        self.inner.set_theme(theme);
    }
    fn asks(&self) -> bool {
        true
    }
    fn expired(&self) -> bool {
        self.answer.retired.get()
    }
}
