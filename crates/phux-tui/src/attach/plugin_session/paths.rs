//! Correlated ordinary host search answers and their portable bounded projection.
use phux_plugin::wire::{
    EffectResult, EffectValue, MAX_PATH_BYTES, MAX_PATH_TOTAL_BYTES, MAX_PATHS,
};
use phux_protocol::wire::frame::{ErrorCode, PathQueryResult, PathStatus};

pub(in crate::attach) struct PathWait {
    pub effect_id: u64,
    pub request_id: u32,
    pub root: String,
    pub answer: Option<PathAnswer>,
}
pub(in crate::attach) enum PathAnswer {
    Native(PathQueryResult),
    Error(ErrorCode, String),
}

impl PathAnswer {
    pub(in crate::attach) fn rooted_at(&self, root: &str) -> bool {
        match self {
            Self::Native(Ok(results)) => results.root == root,
            Self::Native(Err(error)) => error.root == root,
            Self::Error(..) => true,
        }
    }
}

#[cfg(test)]
mod tests;

pub(in crate::attach) fn project(answer: PathAnswer) -> EffectResult {
    match answer {
        PathAnswer::Native(Ok(results)) => bounded_paths(results),
        PathAnswer::Native(Err(error)) => super::refused(format!(
            "ordinary path search {:?}: {}",
            error.code, error.message
        )),
        PathAnswer::Error(ErrorCode::Unsupported, reason) => EffectResult::Unsupported { reason },
        PathAnswer::Error(_, reason) => super::refused(reason),
    }
}

fn bounded_paths(results: phux_protocol::wire::frame::PathResults) -> EffectResult {
    let mut paths = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut bytes = 0;
    let mut truncated = results.status != PathStatus::Complete;
    for row in results.rows {
        if !admit_path(&row.path, &paths, bytes) || !seen.insert(row.path.clone()) {
            truncated = true;
            continue;
        }
        bytes += row.path.len();
        paths.push(row.path);
    }
    super::success(EffectValue::Paths { paths, truncated })
}
fn admit_path(path: &str, paths: &[String], bytes: usize) -> bool {
    if path.is_empty() || path.contains('\0') || path.len() > MAX_PATH_BYTES {
        return false;
    }
    paths.len() < MAX_PATHS && bytes + path.len() <= MAX_PATH_TOTAL_BYTES
}

impl super::Sessions {
    /// Only the exact private request consumes its answer. The native picker gets
    /// every other answer, including replies to its concurrent query.
    pub(in crate::attach) fn route_path_reply(
        &mut self,
        reply: Option<(u32, PathQueryResult)>,
    ) -> Option<(u32, PathQueryResult)> {
        let (request_id, result) = reply?;
        if let Some(super::Pending::Paths(wait)) = self
            .active
            .as_mut()
            .and_then(|invocation| invocation.pending.as_mut())
            && wait.request_id == request_id
        {
            wait.answer = Some(PathAnswer::Native(result));
            return None;
        }
        Some((request_id, result))
    }

    pub(in crate::attach) fn observe_path_error(
        &mut self,
        frame: &phux_protocol::wire::frame::FrameKind,
    ) {
        let phux_protocol::wire::frame::FrameKind::Error {
            request_id: Some(request_id),
            code,
            message,
        } = frame
        else {
            return;
        };
        if let Some(super::Pending::Paths(wait)) = self
            .active
            .as_mut()
            .and_then(|invocation| invocation.pending.as_mut())
            && wait.request_id == *request_id
        {
            wait.answer = Some(PathAnswer::Error(*code, message.clone()));
        }
    }
}
