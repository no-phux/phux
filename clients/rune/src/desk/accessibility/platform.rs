//! What macOS says about the display: reduce transparency and the text
//! size, and when either may have changed.

use std::cell::{Cell, OnceCell, RefCell};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{MainThreadMarker, MainThreadOnly, class, define_class, msg_send, sel};
use objc2_foundation::NSString;
use rune::Waker;

use super::ContentSize;

/// The app came to the front. Text size posts nothing public, and
/// changing it means leaving for System Settings and coming back.
const ACTIVE: &str = "NSApplicationDidBecomeActiveNotification";
/// `AppKit`'s name for the notification, `NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification`.
const CHANGED: &str = "NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification";

thread_local! {
    /// The observer AppKit holds weakly, set once on the main thread.
    static OBSERVER: OnceCell<Retained<Observer>> = const { OnceCell::new() };
    /// Display-option changes AppKit has posted since launch.
    static CHANGES: Cell<u64> = const { Cell::new(0) };
    /// Each window's waker, woken by a change.
    static WAKERS: RefCell<Vec<Waker>> = const { RefCell::new(Vec::new()) };
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PhuxRuneDisplayOptions"]
    struct Observer;

    impl Observer {
        #[unsafe(method(displayOptionsChanged:))]
        fn display_options_changed(&self, _note: &AnyObject) {
            CHANGES.set(CHANGES.get() + 1);
            WAKERS.with_borrow(|wakers| wakers.iter().for_each(|wake| wake()));
        }
    }
);

/// Start listening, once per process, on the main thread.
fn observe(mtm: MainThreadMarker) {
    OBSERVER.with(|cell| {
        if cell.get().is_some() {
            return;
        }
        // Safety: `Observer` declares no ivars, so `NSObject`'s `init` is
        // its initializer; `alloc` on the main thread is checked by `mtm`.
        let observer: Retained<Observer> = unsafe { msg_send![Observer::alloc(mtm), init] };
        let name = NSString::from_str(CHANGED);
        // Safety: the shared workspace and its notification center live
        // for the process; the observer is kept in `OBSERVER` for as
        // long, and this runs on the main thread (checked by `mtm`).
        unsafe {
            let workspace: Retained<AnyObject> = msg_send![class!(NSWorkspace), sharedWorkspace];
            let center: Retained<AnyObject> = msg_send![&workspace, notificationCenter];
            let _: () = msg_send![
                &center,
                addObserver: &*observer,
                selector: sel!(displayOptionsChanged:),
                name: &*name,
                object: std::ptr::null::<AnyObject>()
            ];
            let center: Retained<AnyObject> =
                msg_send![class!(NSNotificationCenter), defaultCenter];
            let _: () = msg_send![
                &center,
                addObserver: &*observer,
                selector: sel!(displayOptionsChanged:),
                name: &*NSString::from_str(ACTIVE),
                object: std::ptr::null::<AnyObject>()
            ];
        }
        let _ = cell.set(observer);
    });
}

/// Accessibility ▸ Display ▸ Text size. `AppKit` has no getter; the
/// setting is `global` in `com.apple.universalaccess`'s
/// `FontSizeCategory`, absent until it is first moved.
fn text_size() -> ContentSize {
    let suite = NSString::from_str("com.apple.universalaccess");
    let key = NSString::from_str("FontSizeCategory");
    // Safety: documented `NSUserDefaults` calls; `initWithSuiteName:` and
    // both lookups may return nil, and `global` is used as a string only
    // once its class says it is one.
    let raw = unsafe {
        let defaults: Option<Retained<AnyObject>> = msg_send![
            msg_send![class!(NSUserDefaults), alloc],
            initWithSuiteName: &*suite
        ];
        let sizes: Option<Retained<AnyObject>> =
            defaults.and_then(|defaults| msg_send![&defaults, dictionaryForKey: &*key]);
        let global: Option<Retained<AnyObject>> =
            sizes.and_then(|sizes| msg_send![&sizes, objectForKey: &*NSString::from_str("global")]);
        global.and_then(|global| global.downcast::<NSString>().ok())
    };
    raw.map_or_else(ContentSize::default, |raw| {
        ContentSize::from_macos(&raw.to_string())
    })
}

/// The change count and the settings, when they may differ from what was
/// last `read`. Registers `waker` for the next change.
pub(super) fn read(waker: Option<&Waker>, read: Option<u64>) -> Option<(u64, bool, ContentSize)> {
    let mtm = MainThreadMarker::new()?;
    observe(mtm);
    if let Some(waker) = waker {
        WAKERS.with_borrow_mut(|wakers| {
            if !wakers.iter().any(|w| std::sync::Arc::ptr_eq(w, waker)) {
                wakers.push(waker.clone());
            }
        });
    }
    let changes = CHANGES.get();
    if read == Some(changes) {
        return None;
    }
    // Safety: a documented `NSWorkspace` getter, on the main thread.
    let reduce: bool = unsafe {
        let workspace: Retained<AnyObject> = msg_send![class!(NSWorkspace), sharedWorkspace];
        msg_send![&workspace, accessibilityDisplayShouldReduceTransparency]
    };
    Some((changes, reduce, text_size()))
}
