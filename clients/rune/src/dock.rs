//! The Dock icon's count: a label on `NSApp.dockTile`. Keep this until Rune's
//! `set_taskbar` drops destroyed windows from its summed badge map; otherwise
//! recreating a host can retain the old count. See phux-bxvht.

/// Show `count` on the Dock icon; zero clears it. Headless runs have no tile.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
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
