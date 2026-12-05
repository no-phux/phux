//! Native captured-host search and committed terminal observation.
use super::{EffectResult, EffectValue, EventEnv, Invocation, Pending, refused, success};
use crate::attach::plugin_session::paths::{PathWait, project};
use phux_plugin::wire::{MAX_PATH_QUERY_BYTES, MAX_SCREEN_BYTES};
use phux_protocol::wire::frame::FrameKind;

impl<W: crate::attach::RenderSink> EventEnv<'_, '_, W> {
    pub(super) async fn extension_list_paths(
        &mut self,
        invocation: &mut Invocation,
        id: u64,
        query: &str,
    ) -> Result<(bool, bool), super::AttachError> {
        let result = self.send_extension_path_query(invocation, id, query).await;
        if let Some(result) = result {
            invocation.reply(id, result);
        }
        Ok((true, true))
    }

    async fn send_extension_path_query(
        &mut self,
        invocation: &mut Invocation,
        id: u64,
        query: &str,
    ) -> Option<EffectResult> {
        if query.len() > MAX_PATH_QUERY_BYTES || query.contains('\0') {
            return Some(refused("path query exceeds native bounds"));
        }
        if !self
            .conn
            .server_features_ext()
            .contains(phux_protocol::ServerFeatureExt::PathQuery)
        {
            return Some(EffectResult::Unsupported {
                reason: "captured server does not advertise ordinary host path queries".into(),
            });
        }
        let Some(anchor) = invocation.anchor.as_ref() else {
            return Some(refused("no captured path-search host"));
        };
        let Some(root) = invocation.cwd.clone().filter(|root| !root.is_empty()) else {
            return Some(refused("captured pane has no observed cwd"));
        };
        let host = anchor.host().cloned();
        let request_id = self.ctx.take_request_id();
        invocation.pending = Some(Pending::Paths(PathWait {
            effect_id: id,
            request_id,
            root: root.clone(),
            answer: None,
        }));
        let frame = FrameKind::PathQuery {
            request_id,
            root,
            query: query.to_owned(),
            recursive: !query.is_empty(),
            host,
        };
        if let Err(error) = self.conn.send(&frame).await {
            invocation.pending = None;
            return Some(refused(format!(
                "ordinary captured-host path query failed: {error}"
            )));
        }
        None
    }

    pub(super) async fn poll_extension_paths(
        &self,
        invocation: &mut Invocation,
    ) -> Result<(bool, bool), super::AttachError> {
        let Some(Pending::Paths(wait)) = invocation.pending.as_mut() else {
            return Ok((true, false));
        };
        let Some(answer) = wait.answer.take() else {
            return Ok((true, false));
        };
        let id = wait.effect_id;
        let captured_root_current = invocation.cwd.as_deref() == Some(wait.root.as_str());
        let reply_is_captured = answer.rooted_at(&wait.root);
        if !captured_root_current || !reply_is_captured {
            invocation.reply(
                id,
                EffectResult::Stale {
                    reason: "path-search reply does not match the captured root".into(),
                },
            );
            return Ok((false, true));
        }
        invocation.pending = None;
        match self.extension_facts(invocation).await {
            Ok(_) => {
                invocation.reply(id, project(answer));
                Ok((true, true))
            }
            Err(result) => {
                invocation.reply(id, result);
                Ok((false, true))
            }
        }
    }

    pub(super) fn extension_read_screen(&self, invocation: &Invocation) -> EffectResult {
        let Some(anchor) = invocation.anchor.as_ref() else {
            return refused("no captured pane to observe");
        };
        let Some(replica) = self.ctx.engine_kernel.published(anchor) else {
            return refused("captured pane has no committed terminal publication");
        };
        let Some(terminal) = replica.engine().terminal() else {
            return refused("captured resource has no ordinary terminal screen");
        };
        let geometry = replica.geometry();
        let mut text = String::new();
        for row in 0..geometry.rows {
            let Some(line) = committed_row(terminal, row, geometry.cols) else {
                return refused("native committed screen selection unavailable");
            };
            if append_bounded(&mut text, &line) {
                return success(EffectValue::Screen {
                    text,
                    truncated: true,
                });
            }
            if row + 1 < geometry.rows && append_bounded(&mut text, "\n") {
                return success(EffectValue::Screen {
                    text,
                    truncated: true,
                });
            }
        }
        success(EffectValue::Screen {
            text,
            truncated: false,
        })
    }
}

fn committed_row(
    terminal: &libghostty_vt::Terminal<'_, '_>,
    row: u16,
    cols: u16,
) -> Option<String> {
    crate::attach::copy::extract_selection_text(
        terminal,
        crate::render::overlay::CopyRequest {
            start_row: row,
            end_row: row,
            start_col: 0,
            end_col: cols.saturating_sub(1),
            mouse_anchor_screen: None,
            rectangle: true,
            cursor_row: row,
            cursor_col: 0,
            grab: crate::render::overlay::SelectionGrab::Rect,
        },
    )
}

/// True only when actual observation bytes were omitted, never split UTF-8.
fn append_bounded(text: &mut String, tail: &str) -> bool {
    for character in tail.chars() {
        if text.len() + character.len_utf8() > MAX_SCREEN_BYTES {
            return true;
        }
        text.push(character);
    }
    false
}

#[cfg(test)]
mod bounds_tests {
    use super::*;
    #[test]
    fn portable_screen_bound_preserves_utf8_and_reports_only_omitted_bytes() {
        let mut text = "é".repeat(MAX_SCREEN_BYTES / 2 - 1);
        assert!(append_bounded(&mut text, "🦀"));
        assert_eq!(text.len(), MAX_SCREEN_BYTES - 2);
        assert!(!append_bounded(&mut text, "é"));
        assert_eq!(text.len(), MAX_SCREEN_BYTES);
        assert!(!append_bounded(&mut text, ""));
        assert!(append_bounded(&mut text, "x"));
        assert!(
            EffectValue::Screen {
                text,
                truncated: true
            }
            .validate_bounds()
            .is_ok()
        );
    }
}
