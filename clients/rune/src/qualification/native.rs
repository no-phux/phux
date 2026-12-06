//! Native fixture placement and read-only focus facts. Never activation or global input.

#[cfg(target_os = "macos")]
pub(super) fn configure(app: rune::App<crate::desk::Desk>) -> rune::App<crate::desk::Desk> {
    // Ordinary NSWindow, not a panel or fake host. Float only this disposable fixture
    // and join Spaces (including full-screen Spaces) without changing the user's Space
    // or activating any app. Otherwise an inactive launch can be fully occluded forever.
    const CAN_JOIN_ALL_SPACES: usize = 1;
    const FULL_SCREEN_AUXILIARY: usize = 1 << 8;
    app.macos_window(
        rune::MacWindowOptions::default()
            .level(3)
            .collection_behavior(CAN_JOIN_ALL_SPACES | FULL_SCREEN_AUXILIARY),
    )
}

#[cfg(not(target_os = "macos"))]
pub(super) const fn configure(app: rune::App<crate::desk::Desk>) -> rune::App<crate::desk::Desk> {
    app
}
#[cfg(target_os = "macos")]
#[allow(unsafe_code)] // AppKit reads on the UI thread, within the native handle's borrow.
pub(super) fn focus(window: &rune::WindowHandle) -> serde_json::Value {
    use objc2::runtime::{AnyObject, Bool};
    use objc2::{class, msg_send};
    use rune::raw_window_handle::RawWindowHandle;
    use serde_json::json;

    let result = window.with_raw_handle(|handle| {
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return serde_json::Value::Null;
        };
        // SAFETY: Rune lends its live AppKit NSView on this UI thread. Neither pointer
        // escapes this callback. All messages query this process/window without side effects.
        unsafe {
            let view = handle.ns_view.as_ptr().cast::<AnyObject>();
            let native: *mut AnyObject = msg_send![view, window];
            let key: Bool = msg_send![native, isKeyWindow];
            let visible: Bool = msg_send![native, isVisible];
            let minimized: Bool = msg_send![native, isMiniaturized];
            let occlusion: usize = msg_send![native, occlusionState];
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let active: Bool = msg_send![app, isActive];
            json!({"app_active": active.as_bool(), "key_window": key.as_bool(),
                "visible": visible.as_bool(), "minimized": minimized.as_bool(),
                "unoccluded": occlusion & 2 != 0})
        }
    });
    result.unwrap_or(serde_json::Value::Null)
}

#[cfg(not(target_os = "macos"))]
pub(super) const fn focus(_: &rune::WindowHandle) -> serde_json::Value {
    serde_json::Value::Null
}
