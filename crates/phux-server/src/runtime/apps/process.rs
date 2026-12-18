//! Processes have organization lifecycle records only. Reject stream operations
//! even if a caller reaches app dispatch without checking for a live handle.

use futures_util::future::LocalBoxFuture;
use phux_protocol::wire::frame::{ErrorCode, FrameKind};

use super::{AttachResourceFailure, FrameAdmission, ResourceApp, StreamBootstrap};
use crate::runtime::session_attach::{
    SessionCapture,
    staging::{CaptureFailure, SessionStaging},
};

pub(super) struct ProcessApp;

const NO_STREAM: &str = "a process has no attachable stream or terminal input";

impl ResourceApp for ProcessApp {
    fn stage_session<'a>(
        &'a self,
        _capture: SessionCapture<'a>,
        _staging: &'a mut SessionStaging,
        _pane: crate::state::AttachSnapshotPane,
    ) -> LocalBoxFuture<'a, Result<(), CaptureFailure>> {
        Box::pin(std::future::ready(Ok(())))
    }

    fn bootstrap<'a>(
        &'a self,
        _stream: StreamBootstrap<'a>,
    ) -> LocalBoxFuture<'a, Result<(), AttachResourceFailure>> {
        Box::pin(std::future::ready(Err(AttachResourceFailure {
            generation: None,
            code: ErrorCode::WrongResourceKind,
            message: NO_STREAM.to_owned(),
        })))
    }

    fn frame_admission(&self, _frame: &FrameKind) -> FrameAdmission {
        FrameAdmission::Unrestricted
    }

    fn frame_error(&self, _frame: &FrameKind) -> Option<(ErrorCode, String)> {
        Some((ErrorCode::WrongResourceKind, NO_STREAM.to_owned()))
    }
}
