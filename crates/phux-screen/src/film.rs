//! A stream of one screen or window, and its newest picture.

use std::io::{Error, Result};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::{Duration, Instant};

use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchQueueAttr};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{AllocAnyThread as _, DefinedClass as _, define_class, msg_send};
use objc2_core_graphics::{CGDisplayCopyDisplayMode, CGDisplayMode, CGMainDisplayID};
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_core_video::kCVPixelFormatType_32BGRA;
use objc2_foundation::{NSArray, NSError, NSObject, NSObjectProtocol};
use objc2_screen_capture_kit::{
    SCContentFilter, SCDisplay, SCShareableContent, SCStream, SCStreamConfiguration,
    SCStreamDelegate, SCStreamOutput, SCStreamOutputType, SCWindow,
};

use crate::{Picture, Window};

/// How long macOS may take to say what there is, and to begin.
const ANSWERS_WITHIN: Duration = Duration::from_secs(5);
/// Pictures that macOS has room for at once: the newest one here, the one that
/// is made into a JPEG, and one to draw into.
const ROOM: isize = 4;

/// What is filmed, and how large it is. One that has another size is another.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Of {
    /// A screen.
    Screen {
        /// What `CoreGraphics` calls it.
        id: u32,
        /// Its width and height in pixels, if macOS knows them.
        pixels: Option<(usize, usize)>,
    },
    /// A window, without what lies over it.
    Window {
        /// What macOS calls it.
        id: u32,
        /// Its width and height in points.
        points: (f64, f64),
    },
}

impl Of {
    /// The screen that `CoreGraphics` calls `id`, as it is now.
    #[must_use]
    pub fn screen(id: u32) -> Self {
        let pixels = pixels(id);
        Self::Screen { id, pixels }
    }

    /// This window.
    #[must_use]
    pub const fn window(window: &Window) -> Self {
        Self::Window {
            id: window.id,
            points: (window.width, window.height),
        }
    }
}

/// One screen or window, filmed until this is dropped. macOS shows the person that it is.
#[derive(Debug)]
pub struct Film {
    stream: Retained<SCStream>,
    /// macOS keeps none of its own reference to it.
    _hears: Retained<Hears>,
    seen: Arc<Seen>,
    of: Of,
}

#[expect(
    clippy::non_send_fields_in_send_ty,
    reason = "the comment below says why it may"
)]
// SAFETY: `SCStream` is documented to be used from any thread, and the methods of
// `Hears` are only called by macOS on the queue that it was given.
unsafe impl Send for Film {}
// SAFETY: as above; what is shared of it is `seen`, which has a lock.
unsafe impl Sync for Film {}

#[derive(Debug, Default)]
struct Seen {
    now: Mutex<Now>,
    changes: Condvar,
}

#[derive(Debug, Default)]
struct Now {
    /// How many pictures there were.
    count: u64,
    newest: Option<Picture>,
    /// Why there will be no more.
    ended: Option<String>,
}

impl Seen {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn changes(&self, change: impl FnOnce(&mut Now)) {
        change(&mut self.now());
        self.changes.notify_all();
    }

    /// The first picture after number `after`, or `None` when there is none
    /// `within` that time.
    fn next(&self, after: u64, within: Duration) -> Result<Option<(u64, Picture)>> {
        let ends = Instant::now() + within;
        let mut now = self.now();
        loop {
            if let Some(picture) = now.newest.as_ref().filter(|_| now.count > after) {
                return Ok(Some((now.count, picture.clone())));
            }
            if let Some(why) = &now.ended {
                return Err(Error::other(why.clone()));
            }
            let left = ends.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            let woken = self.changes.wait_timeout(now, left);
            now = woken.unwrap_or_else(PoisonError::into_inner).0;
        }
    }
}

define_class!(
    /// Whom macOS tells of new pictures, and of the end.
    // SAFETY: `NSObject` asks nothing of what derives from it, and there is no `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "PhuxScreenHears"]
    #[ivars = Arc<Seen>]
    #[derive(Debug)]
    struct Hears;

    // SAFETY: it asks nothing more than `NSObject` does.
    unsafe impl NSObjectProtocol for Hears {}

    // SAFETY: the method is as the protocol has it.
    unsafe impl SCStreamOutput for Hears {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn pictured(&self, _: &SCStream, sample: &CMSampleBuffer, kind: SCStreamOutputType) {
            if kind != SCStreamOutputType::Screen {
                return;
            }
            // SAFETY: macOS lends a whole sample for the length of this call.
            // One without pixels says that nothing changed.
            let Some(pixels) = (unsafe { sample.image_buffer() }) else {
                return;
            };
            self.ivars().changes(|now| {
                now.count += 1;
                now.newest = Some(Picture::of(pixels));
            });
        }
    }

    // SAFETY: the method is as the protocol has it.
    unsafe impl SCStreamDelegate for Hears {
        #[unsafe(method(stream:didStopWithError:))]
        fn stopped(&self, _: &SCStream, why: &NSError) {
            let why = why.localizedDescription().to_string();
            self.ivars().changes(|now| now.ended = Some(why));
        }
    }
);

impl Hears {
    fn new(seen: Arc<Seen>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(seen);
        // SAFETY: that is how an `NSObject` begins.
        unsafe { msg_send![super(this), init] }
    }
}

/// Wait for what macOS says on a thread of its own.
fn waits<T>(from: &mpsc::Receiver<std::result::Result<T, String>>) -> Result<T> {
    let said = from.recv_timeout(ANSWERS_WITHIN);
    let said = said.map_err(|_| Error::other("macOS does not answer about its screen"))?;
    said.map_err(Error::other)
}

/// What macOS says is wrong, if anything.
fn wrong(error: *mut NSError) -> Option<String> {
    // SAFETY: macOS gives a whole error or none, for the length of the call.
    let error = unsafe { error.as_ref() }?;
    Some(error.localizedDescription().to_string())
}

struct Content(Retained<SCShareableContent>);
#[expect(
    clippy::non_send_fields_in_send_ty,
    reason = "the comment below says why it may"
)]
// SAFETY: what there was to share is a value that nobody changes.
unsafe impl Send for Content {}

fn content() -> Result<Retained<SCShareableContent>> {
    let (says, said) = mpsc::channel();
    let block = RcBlock::new(
        move |content: *mut SCShareableContent, error: *mut NSError| {
            // SAFETY: macOS gives one or none, which `retain` tells apart.
            let content = unsafe { Retained::retain(content) }.map(Content);
            let content = content
                .ok_or_else(|| wrong(error).unwrap_or_else(|| "macOS shows no screen".to_owned()));
            says.send(content).ok();
        },
    );
    // SAFETY: the block takes what this gives, and is kept by macOS for as long as
    // it needs it.
    unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&block) };
    Ok(waits(&said)?.0)
}

fn display(id: u32) -> Result<Retained<SCDisplay>> {
    // SAFETY: a plain question to an object of ours.
    let displays = unsafe { content()?.displays() };
    // SAFETY: as above.
    let found = displays.iter().find(|one| unsafe { one.displayID() } == id);
    found.ok_or_else(|| Error::other("there is no such screen, or it is asleep"))
}

fn window(id: u32) -> Result<Retained<SCWindow>> {
    // SAFETY: a plain question to an object of ours.
    let windows = unsafe { content()?.windows() };
    // SAFETY: as above.
    let found = windows.iter().find(|one| unsafe { one.windowID() } == id);
    found.ok_or_else(|| Error::other("there is no such window"))
}

/// Its width and height in pixels, not in points, if macOS knows them.
fn pixels(id: u32) -> Option<(usize, usize)> {
    let mode = CGDisplayCopyDisplayMode(id)?;
    let sides = (
        CGDisplayMode::pixel_width(Some(&mode)),
        CGDisplayMode::pixel_height(Some(&mode)),
    );
    (sides.0 > 0 && sides.1 > 0).then_some(sides)
}

/// Its width and height in points.
fn points(display: &SCDisplay) -> (usize, usize) {
    // SAFETY: plain questions to an object of ours.
    let (width, height) = unsafe { (display.width(), display.height()) };
    let side = |points: isize| usize::try_from(points).unwrap_or(0).max(1);
    (side(width), side(height))
}

/// The same shape, no longer than `longest` in either direction, and even: a JPEG
/// has one colour for two pixels.
fn fitting((width, height): (usize, usize), longest: usize) -> (usize, usize) {
    let long = width.max(height).max(1);
    let fits = |side: usize| {
        let side = if long > longest {
            side * longest / long
        } else {
            side
        };
        (side & !1).max(2)
    };
    (fits(width), fits(height))
}

/// What macOS is to film, and how many pixels that has.
fn filter(of: Of) -> Result<(Retained<SCContentFilter>, (usize, usize))> {
    let new = SCContentFilter::alloc();
    match of {
        Of::Screen { id, pixels } => {
            let display = display(id)?;
            let none = NSArray::new();
            // SAFETY: both are ours, and macOS keeps what it needs longer.
            let filter =
                unsafe { SCContentFilter::initWithDisplay_excludingWindows(new, &display, &none) };
            Ok((filter, pixels.unwrap_or_else(|| points(&display))))
        }
        Of::Window { id, points } => {
            let window = window(id)?;
            // SAFETY: as above, and a plain question to an object of ours.
            let (filter, scale) = unsafe {
                let filter = SCContentFilter::initWithDesktopIndependentWindow(new, &window);
                let scale = filter.pointPixelScale();
                (filter, f64::from(scale).max(1.0))
            };
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "no window is less than zero wide, or that large"
            )]
            let side = |points: f64| (points * scale).round() as usize;
            Ok((filter, (side(points.0), side(points.1))))
        }
    }
}

impl Film {
    /// Film that, with at most `rate` pictures a second, none longer than `longest`
    /// pixels in either direction. This waits until macOS began.
    ///
    /// # Errors
    ///
    /// The person did not allow it, or there is no such screen or window now.
    pub fn of(of: Of, rate: u32, longest: usize) -> Result<Self> {
        // A program without windows has no connection to the screen until it asks
        // for something, and `ScreenCaptureKit` ends one that has none.
        let _ = CGMainDisplayID();
        let (filter, sides) = filter(of)?;
        let (width, height) = fitting(sides, longest);
        let rate = i32::try_from(rate.max(1)).unwrap_or(i32::MAX);
        // SAFETY: everything that is given lives for the length of its call, macOS
        // keeps what it needs longer, and the numbers are within what it takes.
        let how = unsafe {
            let how = SCStreamConfiguration::new();
            how.setWidth(width);
            how.setHeight(height);
            how.setMinimumFrameInterval(CMTime::new(1, rate));
            how.setPixelFormat(kCVPixelFormatType_32BGRA);
            how.setQueueDepth(ROOM);
            how.setShowsCursor(true);
            // Of a window nothing but itself, all of it: a place in the picture is
            // one in the window.
            how.setIgnoreShadowsSingleWindow(true);
            how.setIgnoreGlobalClipSingleWindow(true);
            how.setIncludeChildWindows(false);
            how
        };
        let seen = Arc::<Seen>::default();
        let hears = Hears::new(Arc::clone(&seen));
        let queue = DispatchQueue::new("sh.phux.screen", DispatchQueueAttr::SERIAL);
        // SAFETY: as above, and `hears` lives as long as the stream does.
        let stream = unsafe {
            let stream = SCStream::initWithFilter_configuration_delegate(
                SCStream::alloc(),
                &filter,
                &how,
                Some(ProtocolObject::from_ref(&*hears)),
            );
            stream
                .addStreamOutput_type_sampleHandlerQueue_error(
                    ProtocolObject::from_ref(&*hears),
                    SCStreamOutputType::Screen,
                    Some(&queue),
                )
                .map_err(|why| Error::other(why.localizedDescription().to_string()))?;
            stream
        };
        let film = Self {
            stream,
            _hears: hears,
            seen,
            of,
        };
        let (says, said) = mpsc::channel();
        let block = RcBlock::new(move |error: *mut NSError| {
            says.send(wrong(error).map_or(Ok(()), Err)).ok();
        });
        // SAFETY: the block takes what this gives, and macOS keeps it until then.
        unsafe { film.stream.startCaptureWithCompletionHandler(Some(&block)) };
        waits(&said)?;
        Ok(film)
    }

    /// The first picture after number `after`, with its own number, or `None` when
    /// nothing changed `within` that time. The newest one has all changes in it, so
    /// numbers are left out when nobody asked.
    ///
    /// # Errors
    ///
    /// macOS ended the film: the screen or window is gone or asleep, or the person
    /// said so.
    pub fn next(&self, after: u64, within: Duration) -> Result<Option<(u64, Picture)>> {
        self.seen.next(after, within)
    }

    /// What is filmed. When it has another size by now, film it again.
    #[must_use]
    pub const fn what(&self) -> Of {
        self.of
    }
}

impl Drop for Film {
    fn drop(&mut self) {
        // SAFETY: a stream may be told to stop at any time, also when it did.
        unsafe { self.stream.stopCaptureWithCompletionHandler(None) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_fits_and_keeps_its_shape() {
        assert_eq!(fitting((1920, 1080), 2560), (1920, 1080));
        assert_eq!(fitting((5120, 2880), 2560), (2560, 1440));
        assert_eq!(fitting((1080, 3840), 2560), (720, 2560));
        assert_eq!(fitting((1511, 981), 2560), (1510, 980));
        assert_eq!(fitting((1, 9000), 2560), (2, 2560));
    }

    #[test]
    fn who_waits_hears_of_a_change_and_of_the_end() -> Result<()> {
        let seen = Arc::<Seen>::default();
        assert!(seen.next(0, Duration::ZERO)?.is_none());
        let other = Arc::clone(&seen);
        let says = std::thread::spawn(move || {
            other.changes(|now| now.ended = Some("asleep".to_owned()));
        });
        let ended = seen.next(0, Duration::from_secs(10));
        assert!(ended.is_err_and(|why| why.to_string() == "asleep"));
        says.join().map_err(|_| Error::other("it panicked"))
    }
}
