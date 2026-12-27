//! The document apps: a producer-fed, replicated document whose newest
//! version is what every viewer wants (`docs/resource-kinds.md`). One
//! generic app serves every [`DocumentApi`]: the `AccessibilityTree` (JSON),
//! the `PixelSurface` (PNG or JPEG) and the `Document` (any content type).

mod attach;
pub(crate) mod engine;
mod kinds;
