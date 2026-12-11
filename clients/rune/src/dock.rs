//! The Dock icon: its count, a label on `NSApp.dockTile`, its bounce for
//! what needs you, and the sounds alerts play. Keep the count until Rune's
//! `set_taskbar` drops destroyed windows from its summed badge map;
//! otherwise recreating a host can retain the old count. See phux-bxvht.
//!
//! Every macOS path here calls `AppKit`, so the module allows unsafe
//! code once rather than per function.

#![allow(unsafe_code)]

use crate::alerts::Sound;

/// Show `count` on the Dock icon; zero clears it. Headless runs have no tile.
#[cfg(target_os = "macos")]
pub(crate) fn badge(count: usize) {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::NSString;

    let label = (count > 0).then(|| NSString::from_str(&count.to_string()));
    // Safety: `NSApp` and its Dock tile live for the process, and both calls
    // are made on the main thread (Rune's loop, from `poll`).
    unsafe {
        let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
        let tile: Retained<AnyObject> = msg_send![&app, dockTile];
        let label: *const NSString = label.as_deref().map_or(std::ptr::null(), |l| l);
        let _: () = msg_send![&tile, setBadgeLabel: label];
    }
}

#[cfg(not(target_os = "macos"))]
pub(crate) const fn badge(_count: usize) {}

/// `NSRequestUserAttentionType`.
#[cfg(all(target_os = "macos", not(test)))]
const CRITICAL: isize = 0;
#[cfg(all(target_os = "macos", not(test)))]
const INFORMATIONAL: isize = 10;

/// Bounce the Dock icon while another app is in front: until the app comes
/// forward when `critical`, else once. The request to stop it with, or
/// `None` when nothing bounces (the app is in front, or there's no Dock).
#[cfg(all(target_os = "macos", not(test)))]
pub(crate) fn attention(critical: bool) -> Option<isize> {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};

    if rune::is_headless() {
        return None;
    }
    let kind = if critical { CRITICAL } else { INFORMATIONAL };
    // Safety: `NSApp` lives for the process; called on the main thread.
    let request: isize = unsafe {
        let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
        msg_send![&app, requestUserAttention: kind]
    };
    // AppKit answers 0 when the app is already in front.
    (request != 0).then_some(request)
}

/// Stop a bounce [`attention`] started.
#[cfg(all(target_os = "macos", not(test)))]
pub(crate) fn stop_attention(request: isize) {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};

    // Safety: as in `attention`.
    unsafe {
        let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
        let _: () = msg_send![&app, cancelUserAttentionRequest: request];
    }
}

/// Play `sound`: the system's alert sound, a system sound by name
/// (`/System/Library/Sounds`), or a sound file.
#[cfg(all(target_os = "macos", not(test)))]
pub(crate) fn play(sound: &Sound) {
    use std::cell::RefCell;

    use objc2::rc::{Allocated, Retained};
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::NSString;

    #[link(name = "AppKit", kind = "framework")]
    unsafe extern "C" {
        fn NSBeep();
    }
    thread_local! {
        /// The sound playing, held until the next: AppKit stops a sound
        /// nothing holds.
        static PLAYING: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
    }
    if rune::is_headless() {
        return;
    }
    let name = match sound {
        Sound::Off => return,
        // Safety: AppKit's own alert sound, on the main thread.
        Sound::Alert => return unsafe { NSBeep() },
        Sound::Named(name) => name,
    };
    let text = NSString::from_str(name);
    // Safety: NSSound made and played on the main thread; a name or file it
    // can't read gives nil, which plays nothing.
    let made: Option<Retained<AnyObject>> = unsafe {
        if name.contains('/') {
            let blank: Allocated<AnyObject> = msg_send![class!(NSSound), alloc];
            msg_send![blank, initWithContentsOfFile: &*text, byReference: true]
        } else {
            msg_send![class!(NSSound), soundNamed: &*text]
        }
    };
    if let Some(made) = made {
        // Safety: as above.
        let _: bool = unsafe { msg_send![&made, play] };
        PLAYING.set(Some(made));
    }
}

#[cfg(all(not(target_os = "macos"), not(test)))]
pub(crate) const fn attention(_critical: bool) -> Option<isize> {
    None
}

#[cfg(all(not(target_os = "macos"), not(test)))]
pub(crate) const fn stop_attention(_request: isize) {}

#[cfg(all(not(target_os = "macos"), not(test)))]
pub(crate) const fn play(_sound: &Sound) {}

#[cfg(test)]
pub(crate) use record::{attention, play, stop_attention};

/// Tests never bounce the Dock or play a sound: they record what would.
#[cfg(test)]
pub(crate) mod record {
    use std::cell::RefCell;

    use super::Sound;

    /// What a test's alerts asked of the Dock.
    #[derive(Debug, Default, Clone, PartialEq, Eq)]
    pub(crate) struct Asked {
        /// Each bounce, critical or not.
        pub bounced: Vec<bool>,
        pub stopped: Vec<isize>,
        pub played: Vec<Sound>,
    }

    thread_local! {
        static ASKED: RefCell<Asked> = RefCell::default();
    }

    /// What was asked since the last call.
    pub(crate) fn take() -> Asked {
        ASKED.take()
    }

    pub(crate) fn attention(critical: bool) -> Option<isize> {
        ASKED.with_borrow_mut(|asked| {
            asked.bounced.push(critical);
            isize::try_from(asked.bounced.len()).ok()
        })
    }

    pub(crate) fn stop_attention(request: isize) {
        ASKED.with_borrow_mut(|asked| asked.stopped.push(request));
    }

    pub(crate) fn play(sound: &Sound) {
        if *sound != Sound::Off {
            ASKED.with_borrow_mut(|asked| asked.played.push(sound.clone()));
        }
    }
}
