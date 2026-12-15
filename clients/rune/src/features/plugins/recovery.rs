//! Read-only discovery of the shared store's recoverable Rune receipts. File
//! evidence identifies an adapter, never grants native cleanup authority.
use crate::desk::Desk;
use crate::ui::{Paint, Size, Tokens, button};
use rune::{El, Waker, col, text};
use std::sync::mpsc::Receiver;

pub(crate) struct Row {
    id: String,
    summary: String,
    details: String,
}
#[derive(Default)]
pub(crate) struct State {
    waker: Option<Waker>,
    loading: Option<Receiver<Result<Vec<Row>, String>>>,
    captured: Option<Result<Vec<Row>, String>>,
    selected: Option<String>,
    again: bool,
}
impl State {
    pub(crate) fn listen(&mut self, waker: &Waker) {
        self.waker = Some(waker.clone());
        self.refresh();
    }
    pub(crate) fn refresh(&mut self) {
        if self.loading.is_some() {
            self.again = true;
            return;
        }
        match super::worker(self.waker.clone(), read) {
            Ok(receiver) => self.loading = Some(receiver),
            Err(reason) => self.captured = Some(Err(reason)),
        }
    }
    pub(super) const fn observed(&self) -> bool {
        match &self.captured {
            Some(Ok(rows)) => !rows.is_empty(),
            Some(Err(_)) => true,
            None => false,
        }
    }

    pub(crate) fn poll(&mut self) -> bool {
        let Some(result) = super::receive(&mut self.loading) else {
            return false;
        };
        self.captured = Some(result);
        self.selected = None;
        if std::mem::take(&mut self.again) {
            self.refresh();
        }
        true
    }
}

fn read() -> Result<Vec<Row>, String> {
    let store = phux_plugin::InvocationStore::open(&phux_plugin::InvocationStore::default_path())
        .map_err(|error| error.to_string())?;
    Ok(store
        .entries()
        .map_err(|error| error.to_string())?
        .into_iter()
        .filter_map(row)
        .collect())
}
fn row(entry: phux_plugin::InvocationEntry) -> Option<Row> {
    let Some(receipt) = entry.receipt else {
        return entry.diagnostic.map(|reason| Row {
            id: entry.id.clone(),
            summary: format!("Unattributed courier {}: unreadable evidence", entry.id),
            details: reason,
        });
    };
    let evidence = receipt.evidence()?;
    let value: serde_json::Value = match serde_json::from_str(evidence) {
        Ok(value) => value,
        Err(error) => {
            return Some(Row {
                id: entry.id.clone(),
                summary: format!("Courier {}: unparsed adapter evidence", entry.id),
                details: error.to_string(),
            });
        }
    };
    if value.get("adapter").and_then(serde_json::Value::as_str) != Some("rune") {
        return None;
    }
    let state = if entry.resolved {
        "resolved tombstone: data cleanup pending"
    } else {
        "preserved: execution state unknown"
    };
    Some(Row {
        id: receipt.id().to_owned(),
        summary: format!("Rune courier {} — {state}", receipt.id()),
        details: format!(
            "{}\nFile evidence is diagnostic, not authority to retry creation or terminate resources.\n{}",
            receipt.invocation_path().display(),
            serde_json::to_string_pretty(&value).unwrap_or_else(|error| error.to_string())
        ),
    })
}

pub(super) fn view(desk: &Desk, t: &Tokens) -> El {
    let state = &desk.plugins.health.recovery;
    let mut body = col().w_full().gap(t.space.s2).child(words("Recoverable shared courier receipts (read-only; not a Running claim or native cleanup permission).", t));
    let rows = match &state.captured {
        Some(Ok(rows)) => rows,
        Some(Err(reason)) => {
            return body.child(words(
                format!("Courier recovery observation unavailable: {reason}"),
                t,
            ));
        }
        None => return body.child(words("Courier receipt observation is pending.", t)),
    };
    if let Some(row) = state
        .selected
        .as_ref()
        .and_then(|id| rows.iter().find(|row| row.id == *id))
    {
        return body
            .child(
                button(
                    "extension-courier-back",
                    "All courier receipts",
                    rune_kit::ButtonVariant::Outline,
                    Size::LARGE,
                    t,
                )
                .on_press(|d: &mut Desk| d.plugins.health.recovery.selected = None),
            )
            .child(words(row.details.clone(), t).key("extension-courier-details"));
    }
    if rows.is_empty() {
        body = body.child(words("No recoverable Rune receipts observed.", t));
    }
    for (index, row) in rows.iter().enumerate() {
        let selected = row.id.clone();
        body = body.child(
            t.kit
                .interactive(
                    col()
                        .key(format!("extension-courier-{index}"))
                        .role("button")
                        .focusable(true)
                        .label(row.summary.clone())
                        .w_full()
                        .padding(t.space.s2)
                        .radius(t.radius.sm)
                        .fill(t.roles.layer.raised.paint())
                        .child(words(row.summary.clone(), t)),
                )
                .on_press(move |d: &mut Desk| {
                    d.plugins.health.recovery.selected = Some(selected.clone());
                }),
        );
    }
    body
}
fn words(value: impl rune::IntoTextStr, t: &Tokens) -> El {
    text(value)
        .font(t.ty.mono)
        .color(t.roles.text.dim.paint())
        .wrap_anywhere()
}
