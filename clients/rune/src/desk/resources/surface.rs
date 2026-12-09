//! Latest-frame PNG/JPEG decoding. Rune's cache owns queued jobs even when the UI
//! drops an Image, so submitting every screencast frame makes an unbounded
//! backlog. Each document retains only the latest bytes; cache-wide admission
//! accounting survives document retirement and bounds outstanding work too.

use super::{Body, Document, Resources};

// Rune has at most four native decoder workers. Keep this many outstanding
// document jobs across the entire cache, including jobs whose documents died.
pub(super) const MAX_DECODES: usize = 4;

#[derive(Default, Debug)]
pub(super) struct Decodes {
    outstanding: Vec<rune::Image>,
    #[cfg(test)]
    pub(super) started: usize,
}

impl Decodes {
    pub(super) fn reap(&mut self) {
        self.outstanding.retain(|image| !complete(image));
    }

    fn available(&mut self) -> bool {
        self.reap();
        self.outstanding.len() < MAX_DECODES
    }

    fn load(&mut self, cache: &rune::ImageCache, bytes: &[u8]) -> Option<rune::Image> {
        if !self.available() {
            return None;
        }
        let image = cache.load(bytes.to_vec());
        self.outstanding.push(image.clone());
        #[cfg(test)]
        {
            self.started += 1;
        }
        Some(image)
    }
}

impl Resources {
    /// A window renewal reuses the cache, so it must also reuse its admission
    /// accounting, even though every old resource/document is discarded.
    pub(in crate::desk) fn carry_images(&mut self, next: &mut Self) {
        next.images = self.images.take();
        next.decodes = std::mem::take(&mut self.decodes);
        next.viewers = std::mem::take(&mut self.viewers);
    }
}

#[derive(Default, Debug)]
pub(super) struct Surface {
    pub(super) flight: Option<Decode>,
    pub(super) pending: Option<Vec<u8>>,
    /// The picture on screen is from before a detach: it stays, veiled,
    /// until the producer's next one lands.
    stale: bool,
    #[cfg(test)]
    pub(super) started: usize,
}

#[derive(Debug)]
pub(super) struct Decode {
    pub(super) image: rune::Image,
    present: bool,
}

fn complete(image: &rune::Image) -> bool {
    // Rune publishes its decode result before setting Pixels/mips. A
    // successful replacement must have actual uploadable pixels too.
    image.is_ready() && (image.error().is_some() || image.pixels().size() != (0, 0))
}

impl Document {
    /// The picture shown is the last one from before a detach.
    pub(crate) const fn surface_stale(&self) -> bool {
        self.surface.stale
    }

    /// The producer went away. A picture it already drew stays on screen,
    /// stale, until a reattach brings the next; anything less waits again.
    pub(super) fn detach_surface(&mut self) {
        self.invalidate_surface();
        let drawn = matches!(&self.body, Body::Surface(image)
            if complete(image) && image.error().is_none());
        if drawn {
            self.surface.stale = true;
        } else {
            self.body = Body::Pending;
        }
    }

    /// Bytes that start with a PNG, JPEG, GIF or WebP signature matching
    /// their content type (`document_view::raster_type`: PNG or JPEG for a
    /// surface, the declared type for a typed document). The cache would
    /// also decode SVG, so a signature check, not a declared type, is what
    /// keeps SVG out. Full validation, 8192-side / 256 MiB decode limits,
    /// and mip generation remain on Rune's real decoder workers.
    pub(super) fn publish_image(
        &mut self,
        bytes: &[u8],
        images: Option<&rune::ImageCache>,
        decodes: &mut Decodes,
    ) {
        if bytes.is_empty() {
            self.invalidate_surface();
            self.surface.stale = false;
            self.body = Body::Empty;
            return;
        }
        let Some(cache) = images else {
            self.invalidate_surface();
            self.surface.stale = false;
            self.body = Body::Invalid("Image decoder unavailable; reopen this window.".to_owned());
            return;
        };
        if self.surface.flight.is_some() {
            self.surface.pending = Some(bytes.to_vec());
        } else {
            self.start_surface(bytes, cache, decodes);
        }
    }

    fn start_surface(&mut self, bytes: &[u8], cache: &rune::ImageCache, decodes: &mut Decodes) {
        let image = decodes.load(cache, bytes);
        if matches!(self.body, Body::Pending | Body::Empty) {
            self.body = Body::Decoding;
        }
        let Some(image) = image else {
            self.surface.pending = Some(bytes.to_vec());
            return;
        };
        self.surface.pending = None;
        // Keep the last completed pixels while the next image decodes. An
        // error stays visible until a later valid image actually completes.
        if matches!(self.body, Body::Decoding) {
            self.body = Body::Surface(image.clone());
        }
        self.surface.flight = Some(Decode {
            image,
            present: true,
        });
        #[cfg(test)]
        {
            self.surface.started += 1;
        }
    }

    pub(super) fn finish_surface(
        &mut self,
        images: Option<&rune::ImageCache>,
        decodes: &mut Decodes,
    ) -> bool {
        if self
            .surface
            .flight
            .as_ref()
            .is_some_and(|job| !complete(&job.image))
        {
            return false;
        }
        let job = self.surface.flight.take().filter(|job| job.present);
        let mut changed = job.is_some();
        if let Some(job) = job {
            self.surface.stale = false;
            self.body = match job.image.error() {
                Some(error) if self.detail.is_some() => {
                    Body::Invalid(format!("Invalid image: {error}"))
                }
                Some(error) => Body::Invalid(format!("Invalid PNG or JPEG: {error}")),
                None => Body::Surface(job.image),
            };
        }
        if self.surface.pending.is_some() && !decodes.available() {
            return changed;
        }
        let pending = self.surface.pending.take();
        if let Some(bytes) = pending {
            let decoding = matches!(self.body, Body::Pending | Body::Empty);
            self.publish_image(&bytes, images, decodes);
            changed |= self.surface.flight.is_some() || decoding;
        }
        changed
    }

    /// Do not orphan a running cache job and immediately queue another. Let
    /// it finish, but never let its obsolete pixels overwrite empty/error or
    /// detached state. Dropping Document drops the pending bytes entirely.
    pub(in crate::desk) fn invalidate_surface(&mut self) {
        self.surface.pending = None;
        if let Some(job) = &mut self.surface.flight {
            job.present = false;
        }
    }
}
