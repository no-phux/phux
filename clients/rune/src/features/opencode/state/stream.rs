use std::sync::Arc;

use super::{
    HashSet, OpenCode, PreparedToolEvent, PreparedToolProgress, StreamDelta, StreamPartLifecycle,
    StreamStep,
};

impl OpenCode {
    /// Fold a zero-DOM streaming delta (`Incoming::Delta`) into its transcript,
    /// preserving the stream-gap barrier and edit log.
    pub(in crate::features::opencode) fn apply_delta(
        &mut self,
        delta: &StreamDelta,
        on: &HashSet<String>,
    ) -> bool {
        let sid = delta.session_id.as_str();
        if !on.contains(sid) {
            return false;
        }
        let at = self.now_ms;
        let Some(session) = self.sessions.get_mut(sid) else {
            return false;
        };
        let mid = delta.assistant_message_id.as_str();
        let ordinal = delta.ordinal.and_then(|o| usize::try_from(o).ok());
        let from = if session.gapped.is_empty() {
            session.transcript.apply_delta_direct(
                sid,
                mid,
                delta.kind.is_text(),
                ordinal,
                &delta.delta,
                at,
            )
        } else {
            session
                .transcript
                .apply_caught_delta_direct(
                    sid,
                    mid,
                    delta.kind.is_text(),
                    ordinal,
                    &delta.delta,
                    at,
                    &mut session.gapped,
                )
                .0
        };
        let Some(changed_from) = from else {
            return false;
        };
        session.record_edit(changed_from);
        true
    }

    /// Fold a zero-DOM `session.step.streamed` frame into its transcript.
    pub(in crate::features::opencode) fn apply_step_streamed(
        &mut self,
        step: &StreamStep,
        on: &HashSet<String>,
    ) -> bool {
        let sid = step.session_id.as_str();
        if !on.contains(sid) {
            return false;
        }
        let at = self.now_ms;
        let Some(session) = self.sessions.get_mut(sid) else {
            return false;
        };
        let when = step.event_created.unwrap_or(at);
        let Some(changed_from) =
            session
                .transcript
                .apply_step_streamed_direct(sid, &step.assistant_message_id, when)
        else {
            return false;
        };
        session.record_edit(changed_from);
        true
    }

    /// Fold a zero-DOM text/reasoning part lifecycle frame into its transcript.
    pub(in crate::features::opencode) fn apply_part_lifecycle(
        &mut self,
        part: &StreamPartLifecycle,
        on: &HashSet<String>,
    ) -> bool {
        let sid = part.session_id.as_str();
        if !on.contains(sid) {
            return false;
        }
        let at = self.now_ms;
        let Some(session) = self.sessions.get_mut(sid) else {
            return false;
        };
        let from = session.transcript.apply_part_lifecycle_direct(
            sid,
            &part.assistant_message_id,
            part.kind.is_text(),
            part.kind.is_ended(),
            part.ordinal.and_then(|o| usize::try_from(o).ok()),
            part.text.as_deref(),
            part.text_phase,
            at,
        );
        let Some(changed_from) = from else {
            return false;
        };
        session.record_edit(changed_from);
        true
    }

    /// Fold a prepared `session.tool.progress` frame, consuming its worker-prepared
    /// payload only when a matching running tool call accepts it.
    pub(in crate::features::opencode) fn apply_tool_progress(
        &mut self,
        session_id: &str,
        assistant_message_id: &str,
        id: &str,
        raw_metadata: Option<&str>,
        prepared: &mut Option<Arc<PreparedToolProgress>>,
        on: &HashSet<String>,
    ) -> bool {
        if !on.contains(session_id) {
            return false;
        }
        let Some(session) = self.sessions.get_mut(session_id) else {
            return false;
        };
        let Some(changed_from) = session.transcript.apply_tool_progress_prepared(
            session_id,
            assistant_message_id,
            id,
            raw_metadata,
            prepared,
        ) else {
            return false;
        };
        session.record_edit(changed_from);
        true
    }

    /// Fold a worker-prepared tool lifecycle frame (`Incoming::ToolEvent`), falling back
    /// losslessly to the retained wire JSON when no prepared payload was supplied.
    pub(in crate::features::opencode) fn apply_tool_event(
        &mut self,
        event: &PreparedToolEvent,
        on: &HashSet<String>,
    ) -> bool {
        let sid = event.session_id.as_str();
        if !on.contains(sid) {
            return false;
        }
        let at = self.now_ms;
        let Some(session) = self.sessions.get_mut(sid) else {
            return false;
        };
        let from = if let Some(payload) = &event.payload {
            session.transcript.apply_tool_event_prepared(
                sid,
                &event.assistant_message_id,
                &event.id,
                payload,
                at,
            )
        } else {
            let data = event
                .materialize_full_data()
                .unwrap_or_else(|| event.lightweight_event_data());
            session.transcript.apply_from(event.event_type(), &data, at)
        };
        let Some(changed_from) = from else {
            return false;
        };
        session.record_edit(changed_from);
        true
    }
}
