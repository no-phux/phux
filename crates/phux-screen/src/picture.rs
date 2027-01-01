//! One picture of a film, as files that others read.

use std::io::{Error, Result};
use std::ptr::NonNull;

use objc2_core_foundation::{CFDictionary, CFMutableData, CFNumber, CFRetained, CFString, CFType};
use objc2_core_graphics::CGImage;
use objc2_core_video::{CVPixelBuffer, CVPixelBufferGetHeight, CVPixelBufferGetWidth};
use objc2_image_io::{
    CGImageDestination, kCGImageDestinationImageMaxPixelSize,
    kCGImageDestinationLossyCompressionQuality,
};
use objc2_video_toolbox::VTCreateCGImageFromCVPixelBuffer;

/// One picture of a screen. macOS lends its pixels and has few of them, so keep
/// it no longer than needed.
#[derive(Debug, Clone)]
pub struct Picture {
    pixels: CFRetained<CVPixelBuffer>,
}

#[expect(
    clippy::non_send_fields_in_send_ty,
    reason = "the comment below says why it may"
)]
// SAFETY: macOS draws into a buffer only while nobody holds it, and here it is only
// read. Counting who holds it is safe on any thread.
unsafe impl Send for Picture {}
// SAFETY: as above.
unsafe impl Sync for Picture {}

impl Picture {
    pub(crate) const fn of(pixels: CFRetained<CVPixelBuffer>) -> Self {
        Self { pixels }
    }

    /// Its width and height in pixels.
    #[must_use]
    pub fn sides(&self) -> (u32, u32) {
        let side = |pixels: usize| u32::try_from(pixels).unwrap_or(u32::MAX);
        (
            side(CVPixelBufferGetWidth(&self.pixels)),
            side(CVPixelBufferGetHeight(&self.pixels)),
        )
    }

    /// As JPEG, of this `quality` between 0 and 1, with one pixel of `every` so
    /// many in both directions.
    ///
    /// # Errors
    ///
    /// macOS could not make one.
    pub fn jpeg(&self, quality: f64, every: u32) -> Result<Vec<u8>> {
        self.written("public.jpeg", quality, every)
    }

    /// As PNG, with one pixel of `every` so many in both directions.
    ///
    /// # Errors
    ///
    /// macOS could not make one.
    pub fn png(&self, every: u32) -> Result<Vec<u8>> {
        self.written("public.png", 1.0, every)
    }

    fn written(&self, kind: &str, quality: f64, every: u32) -> Result<Vec<u8>> {
        let failed = || Error::other(format!("macOS could not make {kind} of its screen"));
        let mut image: *mut CGImage = std::ptr::null_mut();
        // SAFETY: `image` is there to be written to, and no options are given.
        let _ = unsafe {
            VTCreateCGImageFromCVPixelBuffer(&self.pixels, None, NonNull::from(&mut image))
        };
        let image = NonNull::new(image).ok_or_else(failed)?;
        // SAFETY: a function that creates gives away its reference.
        let image = unsafe { CFRetained::from_raw(image) };
        let (width, height) = self.sides();
        let longest = CFNumber::new_i64(width.max(height).div_ceil(every.max(1)).into());
        let quality = CFNumber::new_f64(quality.clamp(0.0, 1.0));
        // SAFETY: constants of the framework, older than any macOS that phux runs on.
        let keys = unsafe {
            [
                kCGImageDestinationImageMaxPixelSize,
                kCGImageDestinationLossyCompressionQuality,
            ]
        };
        let how: [&CFType; 2] = [longest.as_ref(), quality.as_ref()];
        let how = CFDictionary::<CFString, CFType>::from_slices(&keys, &how);
        let data = CFMutableData::new(None, 0).ok_or_else(failed)?;
        // SAFETY: the data has no limit, the kind is one that ImageIO knows, and the
        // options have the types that it wants.
        let is_written = unsafe {
            let to = CGImageDestination::with_data(&data, &CFString::from_str(kind), 1, None);
            let to = to.ok_or_else(failed)?;
            to.add_image(&image, Some(how.as_opaque()));
            to.finalize()
        };
        is_written.then(|| data.to_vec()).ok_or_else(failed)
    }
}
