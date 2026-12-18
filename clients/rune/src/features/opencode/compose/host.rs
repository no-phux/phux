//! `Desk` as session-view's composer and dock host: drafts, sending, Stop,
//! and each answer, all on the pane's write lane (`lane`).

use opencode_kit::client::{Ticket, TicketKind, Write};
use opencode_kit::model::{Attachment, Pending};
use opencode_kit::prompt::Prompt;
use rune::{El, FileDialogOptions, Key, KeyEvent, TextEdit, Tx, col, row, spacer, text};
use session_view::TimelineHost;
use session_view::composer::{self, ComposerHost, attach_button};
use session_view::dock::{self, DockHost};
use session_view::palette::Pal;
use session_view::pickers::PickerHost;

use super::{
    Outgoing, UNCONFIRMED, acp_holds, attach, guard_approval, lane, slash, writable_front,
};
use crate::desk::Desk;

impl ComposerHost for Desk {
    fn composer_edit(&self) -> &TextEdit {
        let compose = &self.features.opencode.compose;
        self.features
            .opencode
            .active
            .as_ref()
            .and_then(|session| compose.drafts.get(session))
            .unwrap_or(&compose.spare)
    }

    fn composer_edit_mut(&mut self) -> &mut TextEdit {
        let oc = &mut self.features.opencode;
        match oc.active.clone() {
            Some(session) => oc.compose.drafts.entry(session).or_default(),
            None => &mut oc.compose.spare,
        }
    }

    fn composer_send(&mut self, tx: &mut Tx) {
        if !ready_to_send(self) {
            return;
        }
        let text = self.composer_edit().text.trim().to_owned();
        let Some((session, _, receipt_lane)) = lane(self) else {
            return;
        };
        if slash::try_dispatch(self, &session, &text, tx) {
            return;
        }
        if self.features.opencode.compose.sending(&session) {
            return;
        }
        let busy = self.is_session_live(&session);
        let id = opencode_kit::client::message_id();
        let sent = text.clone();
        let (agent, model) = self.picked_choice();
        let Some((files, kept)) = attach::take(self, &session, model.as_ref()) else {
            return;
        };
        let prompt = Prompt {
            id: Some(id.clone()),
            text,
            files,
            agent,
            model,
            ..Prompt::default()
        };
        let choice = (prompt.agent.clone(), prompt.model.clone());
        let went = lane(self).is_some_and(|(_, lane, _)| {
            lane.send(Write::Send {
                session: session.clone(),
                prompt,
            })
            .is_ok()
        });
        let compose = &mut self.features.opencode.compose;
        compose.note.remove(&session);
        compose.status.remove(&session);
        compose.unconfirmed.remove(&session);
        if !went {
            compose.attached.restore(&session, kept, Vec::new());
            let why = "Not sent: the connection to OpenCode closed. Your prompt is still in \
                       the field."
                .to_owned();
            compose.outgoing.insert(session, Outgoing::Failed { why });
            return;
        }
        if !sent.is_empty() {
            compose
                .attached
                .history
                .add(composer::history::Entry::of(&TextEdit::new(&sent)), false);
        }
        compose
            .picks
            .send(&id, &session, choice.0.as_deref(), choice.1.as_ref());
        if !busy && !kept.is_empty() {
            opencode_kit::model::set_user_files(&id, kept.clone());
        }
        compose.outgoing.insert(
            session.clone(),
            Outgoing::Sending {
                id: id.clone(),
                lane: receipt_lane,
                text: sent.clone(),
                files: kept,
                busy,
            },
        );
        if !busy {
            self.features
                .opencode
                .push_local_user(&session, id.clone(), sent);
            composer::land(self, &session, &id, "prompt", tx);
        } else if self.smooth_timeline() && !self.reduced_motion() {
            tx.animated();
            tx.motion(session_view::roll::SLIDE);
            tx.follow_edge();
        }
        let edit = self.composer_edit_mut();
        let focused = edit.focused;
        *edit = TextEdit::default();
        edit.focused = focused;
        self.features.opencode.compose.slash.reset();
    }

    fn composer_stop(&mut self, tx: &mut Tx) {
        let Some((session, lane, receipt_lane)) = lane(self) else {
            return;
        };
        if self.features.opencode.compose.stopping(&session) {
            return;
        }
        // Only a tracked Stop hears back that OpenCode stopped the run.
        let stop = Write::Tracked {
            ticket: Ticket {
                kind: TicketKind::Stop,
                session: session.clone(),
                attempt: 0,
            },
            write: Box::new(Write::Interrupt(session.clone())),
        };
        if lane.send(stop).is_ok() {
            let compose = &mut self.features.opencode.compose;
            compose.note.remove(&session);
            compose.stopping.insert(session, receipt_lane);
            tx.instant();
        }
    }

    fn composer_active_option(&self) -> Option<String> {
        slash::active_option_key(self)
    }

    fn composer_border_underlay(&self) -> bool {
        self.phone.is_none()
    }

    fn composer_placeholder(&self) -> String {
        if self.composer_busy() {
            "Send a follow-up".to_owned()
        } else {
            "Ask OpenCode".to_owned()
        }
    }

    /// `+`, then the agent, model and effort the next prompt runs with.
    fn composer_toolbar_items(&self, p: &Pal, _scope: &str, _queues: bool) -> Vec<El> {
        if self.phone.is_some() {
            return phone_actions(self, p);
        }
        let mut items = vec![attach_button::<Self>(p)];
        // A standalone timeline has no parent grid to measure.
        let width = self
            .shown_resource()
            .and_then(|id| self.pane_area(self.layout_owner(id)))
            .map_or(self.window_w, |[width, _]| width);
        if width < 440.0 {
            let height = phux_design::tokens::SPACE.row_h;
            items.push(super::super::view::compact_choices(self, p, height));
            items.extend(session_view::pickers::view::speed_trigger(self, p, false));
        } else {
            items.extend(session_view::pickers::view::triggers(self, p));
            items.push(spacer().key("room").min_w(0.0));
        }
        items
    }

    fn composer_set_hovered(&mut self, hovered: bool) {
        self.pickers_mut().composer_hovered = hovered;
    }

    fn composer_attachments(&self) -> &[Attachment] {
        let oc = &self.features.opencode;
        oc.active
            .as_deref()
            .map_or(&[], |session| oc.compose.attached.files(session))
    }

    fn composer_remove_attachment(&mut self, identity: &str) {
        let oc = &mut self.features.opencode;
        let Some(session) = oc.active.clone() else {
            return;
        };
        oc.compose.attached.remove_file(&session, identity);
        oc.compose.note.remove(&session);
    }

    fn composer_paste_attachment(&mut self, attachment: Attachment) -> bool {
        attach::paste(self, attachment)
    }

    fn composer_paste_files(&mut self, files: &[std::path::PathBuf]) -> bool {
        attach::paths(self, files)
    }

    fn composer_pick_attachment(&mut self, tx: &mut Tx) {
        let Some(front) = writable_front(self).cloned() else {
            return;
        };
        let Some(session) = self.features.opencode.active.clone() else {
            return;
        };
        let Some(conn_gen) = self.features.opencode.live.conn_generation(&front) else {
            return;
        };
        let machine = self.features.opencode.machine.clone();
        let server = self.server_identity();
        let client = self
            .connection
            .client
            .as_ref()
            .map(std::sync::Arc::downgrade);
        let options = FileDialogOptions {
            title: "Attach files".to_owned(),
            ..FileDialogOptions::default()
        };
        tx.open_files(options, move |d: &mut Self, chosen, _| {
            let same_client = match (&client, &d.connection.client) {
                (Some(orig), Some(cur)) => std::ptr::eq(orig.as_ptr(), std::sync::Arc::as_ptr(cur)),
                _ => false,
            };
            if same_client
                && d.server_identity() == server
                && d.features.opencode.machine == machine
                && writable_front(d) == Some(&front)
                && d.features.opencode.active.as_deref() == Some(session.as_str())
                && d.features.opencode.live.conn_generation(&front) == Some(conn_gen)
                && let Ok(Some(paths)) = chosen
            {
                attach::paths(d, &paths);
            }
        });
    }

    fn composer_below_toolbar(&self, p: &Pal) -> Option<El> {
        let session = self.features.opencode.active.as_ref()?;
        let compose = &self.features.opencode.compose;
        let (words, color) = match (compose.outgoing.get(session), compose.note.get(session)) {
            (_, Some(note)) => (note.clone(), p.danger),
            (Some(Outgoing::Failed { why }), None) => (why.clone(), p.danger),
            (_, None) if compose.stopping(session) => ("Stopping…".to_owned(), p.muted),
            (Some(Outgoing::Sending { .. }), None) => ("Sending…".to_owned(), p.muted),
            (Some(Outgoing::Queued { .. }), None) => (
                "Queued: it goes in when the current turn ends.".to_owned(),
                p.muted,
            ),
            (None, None) if compose.unconfirmed(session) => (UNCONFIRMED.to_owned(), p.danger),
            (None, None) => {
                if let Some(status) = compose.status.get(session) {
                    (status.clone(), p.muted)
                } else {
                    return self.phone.as_ref().map(|_| {
                        rune::el()
                            .h(phux_design::tokens::SPACE.s2)
                            .inert()
                            .a11y_hidden()
                    });
                }
            }
        };
        Some(
            row()
                .key("opencode-compose-state")
                .w_full()
                // session-view's own dock inset and gap, so the words sit
                // in the composer's grid.
                .px(session_view::style::DOCK_SIDE)
                .pb(session_view::style::NESTED_GAP)
                .child(
                    text(words)
                        .key("opencode-compose-words")
                        .role("status")
                        .font(session_view::style::UI)
                        .color(color)
                        .grow(1.0)
                        .min_w(0.0)
                        .wrap_anywhere(),
                ),
        )
    }

    fn composer_on_change(&mut self, _tx: &mut Tx) {
        // A new draft replaces what the failed one said.
        let oc = &mut self.features.opencode;
        let Some(session) = oc.active.as_ref() else {
            return;
        };
        let compose = &mut oc.compose;
        if matches!(compose.outgoing.get(session), Some(Outgoing::Failed { .. })) {
            compose.outgoing.remove(session);
        }
        compose.note.remove(session);
        compose.status.remove(session);
        let draft = compose.drafts.get(session).unwrap_or(&compose.spare);
        compose.slash.on_edit(&draft.text);
    }

    fn composer_on_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        if self.pickers().open().is_some() && self.picker_key(ev, tx) {
            return true;
        }
        if slash::on_key(self, ev, tx) {
            return true;
        }
        if self.composer_busy() && session_view::composer::is_stop_shortcut_tx(ev, tx) {
            if !tx.key_repeat() {
                self.composer_stop(tx);
            }
            return true;
        }
        if ev.key == Key::Escape {
            self.composer_edit_mut().focused = false;
            tx.blur();
            return true;
        }
        if self.phone.is_none()
            && let Some(up) = composer::history::arrow_up(ev)
            && let Some(session) = self.features.opencode.active.clone()
        {
            let oc = &mut self.features.opencode;
            let edit = oc.compose.drafts.entry(session.clone()).or_default();
            if oc.compose.attached.history.step(edit, &session, false, up) {
                self.composer_on_change(tx);
                return true;
            }
        }
        if self.phone.is_some() && ev.key == Key::Enter {
            let edit = self.composer_edit_mut();
            if !edit.is_composing() {
                edit.insert("\n");
                self.composer_on_change(tx);
            }
            return true;
        }
        false
    }

    fn composer_docked_actions(&self) -> bool {
        self.phone.is_some()
    }

    fn composer_face(&self, p: &Pal) -> Option<Vec<El>> {
        let face = dock::face(self, p)?;
        // One parent, so the approval guard sees every key the dock's
        // buttons would before they do.
        Some(vec![
            col()
                .key("opencode-dock")
                .w_full()
                .on_key_preview(guard_approval)
                .children(face),
        ])
    }

    fn composer_face_bare(&self) -> bool {
        dock::bare(self)
    }

    fn composer_face_transition(&self) -> rune::Transition {
        dock::face_transition(self.knobs())
    }
}

/// Marked text is still being chosen. Sending now would publish only
/// the committed portion of the draft and discard the composition.
fn ready_to_send(desk: &Desk) -> bool {
    !desk.composer_edit().is_composing() && composer::ready(desk)
}

fn phone_actions(desk: &Desk, p: &Pal) -> Vec<El> {
    let Some(session) = desk.active_session_id() else {
        return Vec::new();
    };
    let compose = &desk.features.opencode.compose;
    let can_send = ready_to_send(desk) && !compose.sending(session);
    let send = phone_action(
        p,
        "opencode-phone-send",
        "Send",
        if can_send {
            dock::Variant::Submit
        } else {
            dock::Variant::Neutral
        },
        can_send,
        Desk::composer_send,
    );
    let actions = row()
        .key("opencode-phone-actions")
        .gap(phux_design::tokens::SPACE.s2)
        .children(desk.composer_busy().then(|| {
            phone_action(
                p,
                "opencode-phone-stop",
                "Stop",
                dock::Variant::Neutral,
                !compose.stopping(session),
                // On desktop, Stop replaces Send and guards its second
                // click. On phone these are separate touch targets.
                Desk::composer_stop,
            )
        }))
        .child(send);
    let done = desk.composer_edit().focused.then(|| {
        phone_action(
            p,
            "opencode-phone-done",
            "Done",
            dock::Variant::Ghost,
            true,
            |d, tx| {
                crate::features::native_field_blur(d);
                tx.blur();
            },
        )
    });
    done.into_iter().chain([spacer(), actions]).collect()
}

fn phone_action(
    p: &Pal,
    key: &str,
    label: &str,
    variant: dock::Variant,
    enabled: bool,
    action: fn(&mut Desk, &mut Tx),
) -> El {
    let touch_min = phux_design::tokens::SPACE.touch_min;
    let button = dock::button(p, key, label, variant, None, enabled)
        .min_w(touch_min)
        .h(touch_min);
    if enabled {
        button.focusable(true).on_press(action)
    } else {
        button
    }
}

impl DockHost for Desk {
    fn dock_refocus(&self) -> bool {
        self.phone.is_none()
    }

    fn dock(&self) -> &dock::Dock {
        &self.features.opencode.compose.dock
    }

    fn dock_mut(&mut self) -> &mut dock::Dock {
        &mut self.features.opencode.compose.dock
    }

    fn dock_pending(&self, id: &str) -> Vec<Pending> {
        let Some(front) = writable_front(self) else {
            return Vec::new();
        };
        let oc = &self.features.opencode;
        let acp = acp_holds(self, front);
        oc.compose
            .pending
            .iter()
            .filter(|p| oc.compose.under(p.session(), id))
            .filter(|p| !(acp && matches!(p, Pending::Permission { .. })))
            .cloned()
            .collect()
    }

    fn dock_parent(&self, id: &str) -> Option<String> {
        self.features
            .opencode
            .compose
            .parents
            .get(id)
            .cloned()
            .flatten()
    }

    fn dock_session_label(&self, id: &str) -> Option<String> {
        self.session_title(id)
    }

    fn dock_reply_permission(&mut self, id: &str, decision: &str) {
        let Some(session) = self.request_session(id) else {
            return;
        };
        let write = Write::Permission {
            session,
            request: id.to_owned(),
            decision: decision.to_owned(),
        };
        self.send_answer(id, write);
    }

    fn dock_submit_form(&mut self, id: &str) {
        let compose = &self.features.opencode.compose;
        let Some(Pending::Form {
            session,
            directory,
            fields,
            ..
        }) = compose.pending.iter().find(|p| p.id() == id).cloned()
        else {
            return;
        };
        let Some(answer) = compose.dock.answer(id, &fields) else {
            return;
        };
        let write = Write::Form {
            session,
            form: id.to_owned(),
            answer,
            directory,
        };
        self.send_answer(id, write);
    }

    fn dock_dismiss_form(&mut self, id: &str) {
        let Some(Pending::Form {
            session, directory, ..
        }) = self
            .features
            .opencode
            .compose
            .pending
            .iter()
            .find(|p| p.id() == id)
            .cloned()
        else {
            return;
        };
        let write = Write::CancelForm {
            session,
            form: id.to_owned(),
            directory,
        };
        self.send_answer(id, write);
    }

    fn dock_waiting(&self, id: &str) -> bool {
        let compose = &self.features.opencode.compose;
        compose.pending.iter().any(|p| p.id() == id)
    }

    fn dock_busy(&self, id: &str) -> bool {
        self.features.opencode.compose.replying.contains_key(id)
    }
}

impl Desk {
    /// The session that raised request `id`.
    fn request_session(&self, id: &str) -> Option<String> {
        let compose = &self.features.opencode.compose;
        let p = compose.pending.iter().find(|p| p.id() == id)?;
        Some(p.session().to_owned())
    }

    /// Send a dock answer, its buttons off until OpenCode settles it. Guards
    /// against duplicate submission and verifies the request is still an
    /// admissible pending decision for the current front pane.
    fn send_answer(&mut self, id: &str, write: Write) {
        if self.features.opencode.compose.replying.contains_key(id) {
            return;
        }
        let Some(active) = self.features.opencode.active.clone() else {
            return;
        };
        if !self.dock_pending(&active).iter().any(|p| p.id() == id) {
            return;
        }
        let Some((_, lane, receipt_lane)) = lane(self) else {
            return;
        };
        if lane.send(write).is_ok() {
            self.features
                .opencode
                .compose
                .replying
                .insert(id.to_owned(), receipt_lane);
        }
    }
}
