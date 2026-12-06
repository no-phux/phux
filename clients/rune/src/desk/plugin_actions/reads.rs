//! Ordinary captured-host path queries and committed terminal publication reads.
//! No client filesystem enumeration, speculative view text or focus fallback.
use super::effects::{refused, success};
use super::{Dialogue, Waiting};
use crate::desk::Desk;
use phux_client_runtime::Client;
use phux_client_runtime::control::{PathAnswer, PathSearchStatus};
use phux_plugin::wire::{
    EffectResult, EffectValue, MAX_PATH_BYTES, MAX_PATH_QUERY_BYTES, MAX_PATH_TOTAL_BYTES,
    MAX_PATHS, MAX_SCREEN_BYTES,
};

impl Desk {
    pub(super) fn plugin_list_paths(&self, d: &mut Dialogue, request: u64, query: &str) -> bool {
        if !bounded_query(query) {
            return d.reply(
                request,
                refused("Path query must be a bounded UTF-8 needle without NUL."),
            );
        }
        let Some(origin) = d.scope.cwd.clone().filter(|s| !s.is_empty()) else {
            return d.reply(request, refused("Captured execution has no observed cwd."));
        };
        let Some(client) = self.connection.client.as_ref() else {
            return d.reply(request, stale());
        };
        let queued = client.with_control(|control| {
            if !super::session::matches_dialogue_control(d, control) {
                return Err(stale());
            }
            let Some(server) = control.server() else {
                return Err(refused("Host capability evidence is absent."));
            };
            let supported =
                phux_protocol::kinds::method_named("PATH_QUERY").is_some_and(|method| {
                    method.advertised(server.features, server.features_ext, server.features_ext2)
                });
            if !supported {
                return Err(EffectResult::Unsupported {
                    reason: "Captured host does not advertise PATH_QUERY.".into(),
                });
            }
            let id = control.path_query(
                origin,
                query.to_owned(),
                !query.is_empty(),
                d.scope.resource.host().cloned(),
            );
            if id == 0 {
                Err(refused(
                    "Native bounded path-query queue did not admit this request.",
                ))
            } else {
                Ok(id)
            }
        });
        match queued {
            Ok(query) => {
                d.waiting = Some(Waiting::Paths { request, query });
                true
            }
            Err(result) => d.reply(request, result),
        }
    }

    /// Called only by the one native path-answer drain. Unknown/stale IDs are
    /// not consumed as a result belonging to this invocation.
    pub(in crate::desk) fn plugin_path_answer(
        &mut self,
        client: &Client,
        answer: &PathAnswer,
    ) -> bool {
        let Some(mut d) = self.plugins.dialogue.take() else {
            return false;
        };
        let Some(Waiting::Paths { request, query }) = d.waiting else {
            self.plugins.dialogue = Some(d);
            return false;
        };
        if query != answer.request_id {
            self.plugins.dialogue = Some(d);
            return false;
        }
        d.waiting = None;
        let result = if self.connection.owns_client(client) && self.plugin_dialogue_current(&d) {
            path_result(answer)
        } else {
            stale()
        };
        if d.reply(request, result) {
            self.plugins.dialogue = Some(d);
        } else {
            self.close_plugin_presentations(&mut d);
        }
        true
    }

    pub(super) fn plugin_read_screen(&self, d: &Dialogue) -> EffectResult {
        if !self.plugin_dialogue_current(d) {
            return stale();
        }
        let Some(client) = self.connection.client.as_ref() else {
            return stale();
        };
        let Some(expected) = d.scope.screen_source else {
            return refused(
                "No committed captured-resource publication was observed at invocation.",
            );
        };
        let Some(frame) = client.publication().acquire(&d.scope.resource) else {
            return refused("Captured committed terminal publication is absent.");
        };
        if !super::session::screen_source_current(expected, (frame.stream_id, frame.bootstrap_id)) {
            return stale();
        }
        let (text, truncated) = screen_text(&frame);
        if !self.plugin_dialogue_current(d) {
            return stale();
        }
        success(EffectValue::Screen { text, truncated })
    }
}

fn bounded_query(query: &str) -> bool {
    // The ordinary host API takes cwd/root separately. This is a literal
    // search needle, not filesystem navigation or an alternate root.
    query.len() <= MAX_PATH_QUERY_BYTES && !query.contains('\0')
}

fn path_result(answer: &PathAnswer) -> EffectResult {
    if let Some(failure) = answer.failure {
        return refused(format!(
            "Captured host path query failed ({failure:?}): {}",
            answer.message.chars().take(1024).collect::<String>()
        ));
    }
    match answer.status {
        Some(PathSearchStatus::Warming) => refused(
            "Captured host path index is warming; no exhaustive result is available yet. No automatic retry was issued.",
        ),
        Some(status) => {
            let (paths, omitted) = bounded_paths(answer);
            success(EffectValue::Paths {
                paths,
                truncated: omitted || status == PathSearchStatus::Truncated,
            })
        }
        None => {
            refused("Host path answer supplied neither a completion status nor a typed result.")
        }
    }
}

fn bounded_paths(answer: &PathAnswer) -> (Vec<String>, bool) {
    let mut paths = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut bytes = 0;
    let mut omitted = false;
    for row in &answer.rows {
        if !admit_path(&row.path, paths.len(), bytes) {
            omitted = true;
            continue;
        }
        if !seen.insert(row.path.as_str()) {
            continue;
        }
        bytes += row.path.len();
        paths.push(row.path.clone());
    }
    (paths, omitted)
}

fn admit_path(path: &str, count: usize, bytes: usize) -> bool {
    !path.is_empty()
        && !path.contains('\0')
        && path.len() <= MAX_PATH_BYTES
        && count < MAX_PATHS
        && bytes + path.len() <= MAX_PATH_TOTAL_BYTES
}

fn screen_text(frame: &phux_client_runtime::publication::GridFrame) -> (String, bool) {
    let mut text = String::new();
    for row in 0..frame.rows {
        let line = frame.row_text(row);
        if row != 0 {
            if text.len() == MAX_SCREEN_BYTES {
                return (text, true);
            }
            text.push('\n');
        }
        let remaining = MAX_SCREEN_BYTES - text.len();
        let mut end = line.len().min(remaining);
        while !line.is_char_boundary(end) {
            end -= 1;
        }
        text.push_str(&line[..end]);
        if end < line.len() {
            return (text, true);
        }
    }
    text.truncate(text.trim_end_matches('\n').len());
    (text, false)
}

fn stale() -> EffectResult {
    EffectResult::Stale {
        reason: "Captured client, source, catalog or execution retired.".into(),
    }
}
