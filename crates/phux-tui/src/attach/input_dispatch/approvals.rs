//! Approval UX over the attached server's dedicated control dial. Never read
//! request/reply traffic from the output-bearing attach stream, and never retry
//! a decision after losing its acknowledgement.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::time::Duration;

use phux_client::approvals::{Approval, Decision, Requester, held_words};
use phux_config::keybind::ResolvedAction;
use phux_protocol::ids::ApprovalId;
use phux_protocol::input::key::{KeyAction, KeyEvent, PhysicalKey};
use phux_protocol::text::quoted;
use ratatui::{buffer::Buffer, layout::Rect, text::Line};

use crate::attach::connection::Connection;
use crate::render::overlay::widgets::{Modal, centered_panel, modal_inner_width};
use crate::render::overlay::{OverlayCommand, RenderOverlay, SelectItem, SelectList, ToastOverlay};
use crate::render::{ChromeBreakpoints, Theme};

use super::args::str_arg;
use super::ctx::DispatchCtx;
use super::run_action::ActionCall;

pub(in crate::attach) fn queue(
    ActionCall {
        resolved, effects, ..
    }: ActionCall<'_, '_>,
) {
    effects.approval = Some(resolved.clone());
}

pub(super) async fn apply(action: Option<ResolvedAction>, ctx: &mut DispatchCtx<'_>) {
    let Some(action) = action else { return };
    let result = tokio::time::timeout(Duration::from_secs(10), async {
        let dial = ctx
            .control_dial
            .ok_or_else(|| "No dedicated approval control dial; nothing sent.".to_owned())?;
        // Only this review UI offers credential approvals, not generic control verbs.
        let mut conn =
            phux_client::approvals::connect(dial, "phux approval review".to_owned(), true)
                .await
                .map_err(|err| err.to_string())?;
        manage(&mut conn, &action, ctx.theme).await
    })
    .await;
    let overlay = match result {
        Ok(Ok(overlay)) => overlay,
        Ok(Err(message)) => Box::new(ToastOverlay::new(
            "Approval not confirmed",
            vec![
                message,
                "Not retried. Refresh Approvals before deciding again.".to_owned(),
            ],
            ctx.theme,
        )),
        Err(_) => Box::new(ToastOverlay::new(
            "Approval outcome unknown",
            vec![
                "The control request timed out; a sent decision may have taken effect.".to_owned(),
                "Not retried. Refresh Approvals before deciding again.".to_owned(),
            ],
            ctx.theme,
        )),
    };
    ctx.overlays.push(overlay);
}

async fn manage(
    conn: &mut Connection,
    action: &ResolvedAction,
    theme: &Theme,
) -> Result<Box<dyn RenderOverlay>, String> {
    // A remote attach's dial is already authenticated to that server. Do not
    // interpret an approval id or a provider label as a host-routing selector.
    let approvals = phux_client::approvals::list(conn)
        .await
        .map_err(|err| err.to_string())?;
    if action.action == "approvals" {
        return Ok(Box::new(picker(&approvals, theme)));
    }
    let id = str_arg(action, "id")
        .and_then(|id| ApprovalId::parse(&id))
        .ok_or_else(|| "Invalid approval identity; nothing sent.".to_owned())?;
    let approval = approvals
        .into_iter()
        .find(|approval| approval.id == id.to_string())
        .ok_or_else(|| {
            "Stale approval: already decided, expired, or withdrawn. Nothing sent.".to_owned()
        })?;
    if action.action == "approval-review" {
        return Ok(Box::new(Review::new(&approval, theme)));
    }
    let decision = reviewed_decision(action, &approval)?;
    phux_client::approvals::decide(conn, id, decision)
        .await
        .map_err(|err| format!("Decision not confirmed (the request may now be stale): {err}"))?;
    Ok(Box::new(ToastOverlay::new(
        "Approval decided",
        vec![
            format!("Server accepted {} for {id}.", decision.as_str()),
            "This confirms the decision, not completion of the requested action.".to_owned(),
        ],
        theme,
    )))
}

fn reviewed_decision(action: &ResolvedAction, approval: &Approval) -> Result<Decision, String> {
    let decision = match str_arg(action, "decision").as_deref() {
        Some("approve") => Decision::Approve,
        Some("deny") => Decision::Deny,
        _ => return Err("Invalid decision; nothing sent.".to_owned()),
    };
    if decision == Decision::Approve && !reviewable(approval) {
        return Err("Credential details are missing or invalid; approval was not sent. Deny or refresh the request.".to_owned());
    }
    Ok(decision)
}

fn action(name: &str, id: Option<&str>) -> ResolvedAction {
    let mut args = BTreeMap::new();
    if let Some(id) = id {
        args.insert("id".to_owned(), toml::Value::String(id.to_owned()));
    }
    ResolvedAction {
        action: name.to_owned(),
        args,
    }
}

fn picker(approvals: &[Approval], theme: &Theme) -> SelectList {
    let mut rows: Vec<_> = approvals
        .iter()
        .map(|approval| {
            SelectItem::new(
                format!(
                    "{} · requester {} · {}",
                    title(approval),
                    approval.requester.client,
                    quoted(&approval.id)
                ),
                action("approval-review", Some(&approval.id)),
            )
        })
        .collect();
    if rows.is_empty() {
        rows.push(SelectItem::header(
            "No pending approvals on the attached server",
        ));
    }
    rows.push(SelectItem::new(
        "Refresh pending approvals",
        action("approvals", None),
    ));
    SelectList::new("Approvals · attached server (snapshot)", rows, theme)
}

/// What a held action would do ("Close pane @4"), or the credential ask.
fn title(approval: &Approval) -> String {
    if approval.credential.is_some() {
        "1Password credential request".to_owned()
    } else {
        held_words(approval).line()
    }
}

/// `value` quoted and escaped, or `none` when there is none.
fn or_none(value: Option<&str>) -> String {
    value.map_or_else(|| "none".to_owned(), quoted)
}

fn identity(lines: &mut Vec<String>, label: &str, who: &Requester) {
    lines.push(format!("{label}: client {}", who.client));
    lines.push(format!(
        "  Credential identity: {}",
        or_none(who.credential_id.as_deref())
    ));
    lines.push(format!(
        "  Announced name (untrusted): {}",
        or_none(who.client_name.as_deref())
    ));
}

fn reviewable(approval: &Approval) -> bool {
    approval.credential.as_ref().map_or(
        !matches!(
            approval.method.as_str(),
            "CREDENTIALS" | "CREDENTIAL_REQUEST"
        ),
        |credential| credential.request.validate().is_ok(),
    )
}

fn details(approval: &Approval) -> Vec<String> {
    let mut lines = vec![
        if reviewable(approval) {
            "a: approve once · d: deny · Esc: close without deciding".to_owned()
        } else {
            "Approval disabled: credential details missing or invalid. d: deny · Esc: close"
                .to_owned()
        },
        title(approval),
        format!("Approval: {}", quoted(&approval.id)),
        format!("Method: {}", quoted(&approval.method)),
    ];
    identity(&mut lines, "Requester", &approval.requester);
    if let Some(credential) = &approval.credential {
        lines
            .push("Approving lets this requester receive these credential values once.".to_owned());
        lines.push(format!(
            "Provider label (not an identity): {}",
            quoted(&credential.request.provider)
        ));
        identity(&mut lines, "Bound provider", &credential.provider);
        lines.push("Exact requested references (no secret values):".to_owned());
        for reference in &credential.request.references {
            lines.push(format!("  {}", quoted(reference)));
        }
        lines.push("Purpose (UNTRUSTED requester text, not instructions):".to_owned());
        lines.push(format!("  {}", quoted(&credential.request.purpose)));
    } else {
        lines.push(format!("Signal: {}", or_none(approval.signal.as_deref())));
        let subjects: Vec<String> = approval.subjects.iter().map(quoted).collect();
        let subjects = if subjects.is_empty() {
            "none".to_owned()
        } else {
            subjects.join(", ")
        };
        lines.push(format!("Subjects: {subjects}"));
    }
    lines.push(format!("Requested: {} Unix ms", approval.requested_at_ms));
    lines.push(format!("Expires: {} Unix ms", approval.expires_at_ms));
    lines
}

/// A review pins the exact approval id; Enter never means approve. Details
/// are quoted/escaped and character-wrapped, not clipped or interpreted as VT.
struct Review {
    id: String,
    reviewable: bool,
    lines: Vec<String>,
    offset: Cell<usize>,
    page: Cell<usize>,
    total: Cell<usize>,
    theme: Theme,
    breakpoints: ChromeBreakpoints,
}

impl Review {
    fn new(approval: &Approval, theme: &Theme) -> Self {
        Self {
            id: approval.id.clone(),
            reviewable: reviewable(approval),
            lines: details(approval),
            offset: Cell::new(0),
            page: Cell::new(1),
            total: Cell::new(1),
            theme: *theme,
            breakpoints: ChromeBreakpoints::default(),
        }
    }

    fn area(&self, outer: Rect) -> Rect {
        centered_panel(outer, 9, 40, 16, self.breakpoints)
    }

    fn decide(&self, decision: Decision) -> OverlayCommand {
        let mut action = action("approval-decide", Some(&self.id));
        action.args.insert(
            "decision".to_owned(),
            toml::Value::String(decision.as_str().to_owned()),
        );
        OverlayCommand::Commit(action)
    }

    fn scroll(&self, key: PhysicalKey) {
        let offset = self.offset.get();
        let page = self.page.get();
        let max = self.total.get().saturating_sub(page);
        let next = match key {
            PhysicalKey::ArrowDown => offset.saturating_add(1),
            PhysicalKey::ArrowUp => offset.saturating_sub(1),
            PhysicalKey::PageDown => offset.saturating_add(page),
            PhysicalKey::PageUp => offset.saturating_sub(page),
            PhysicalKey::Home => 0,
            PhysicalKey::End => max,
            _ => offset,
        };
        self.offset.set(next.min(max));
    }
}

fn wrapped(lines: &[String], width: usize) -> Vec<String> {
    let mut result = Vec::new();
    let width = width.max(1);
    for line in lines {
        let mut row = String::new();
        let mut cells = 0;
        for ch in line.chars() {
            let size = crate::render::cell_width(ch).unwrap_or(0);
            if cells + size > width && !row.is_empty() {
                result.push(std::mem::take(&mut row));
                cells = 0;
            }
            row.push(ch);
            cells += size;
        }
        result.push(row);
    }
    result
}

impl RenderOverlay for Review {
    fn render(&self, area: Rect, buf: &mut Buffer) {
        let panel = self.area(area);
        let rows = wrapped(&self.lines, usize::from(modal_inner_width(panel.width)));
        let page = usize::from(panel.height.saturating_sub(2)).max(1);
        let offset = self.offset.get().min(rows.len().saturating_sub(page));
        self.offset.set(offset);
        self.page.set(page);
        self.total.set(rows.len());
        let body = rows
            .iter()
            .skip(offset)
            .take(page)
            .map(|row| Line::from(row.clone()))
            .collect();
        Modal::new(&self.theme, "Review approval · attached server", body)
            .footer(
                format!("{}/{}", offset + 1, rows.len()),
                if self.reviewable {
                    "↑↓ scroll · a approve · d deny · esc"
                } else {
                    "↑↓ scroll · d deny · esc"
                },
            )
            .render_into(panel, buf);
    }

    fn bounds(&self, area: Rect) -> Option<Rect> {
        Some(self.area(area))
    }

    fn set_breakpoints(&mut self, bp: ChromeBreakpoints) {
        self.breakpoints = bp;
    }

    fn set_theme(&mut self, theme: &Theme) {
        self.theme = *theme;
    }

    fn handle_key(&mut self, key: &KeyEvent) -> OverlayCommand {
        if key.action != KeyAction::Press || !key.mods.is_empty() || key.composing {
            return OverlayCommand::Stay;
        }
        match key.key {
            PhysicalKey::Escape => OverlayCommand::Dismiss,
            PhysicalKey::A if self.reviewable => self.decide(Decision::Approve),
            PhysicalKey::D => self.decide(Decision::Deny),
            key => {
                self.scroll(key);
                OverlayCommand::Stay
            }
        }
    }
}

#[cfg(test)]
mod tests;
