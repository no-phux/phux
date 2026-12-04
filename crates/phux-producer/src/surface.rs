//! `phux agent surface mirror|targets`: a window or a display as a
//! `PixelSurface`, and how a surface or page mirror encodes its frames.

pub use crate::surface_mirror::{MirrorArgs, run_mirror};
pub use crate::surface_targets::{CaptureTarget, list as targets};

/// `--format`, `--quality` and `--max-width`, checked: the JPEG quality
/// when frames are JPEG, and the widest frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frames {
    pub jpeg: Option<u8>,
    pub max_width: Option<u32>,
}
