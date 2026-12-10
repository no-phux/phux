//! The system's Quick Look panel (`QLPreviewPanel`), as Finder shows it.
//!
//! The panel asks the responder chain who controls it. Rune's windows and
//! app delegate are winit's classes, which Rune doesn't let the app extend,
//! so the three controller methods are added to those classes at runtime;
//! they accept control only while there is something to preview. A data
//! source of Rune's own hands the panel the files.

#![allow(unsafe_code)]

use std::cell::RefCell;
use std::ffi::CStr;
use std::path::PathBuf;

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, NSObject, Sel};
use objc2::{AnyThread, define_class, msg_send, sel};
use objc2_foundation::NSString;

#[link(name = "Quartz", kind = "framework")]
unsafe extern "C" {}

/// The responders in winit's chain that take the panel's questions: the
/// window and, after every window, the app delegate.
const CONTROLLERS: [&CStr; 2] = [c"WinitWindow", c"WinitApplicationDelegate"];

/// `acceptsPreviewPanelControl:`'s type encoding: a BOOL (`B` on Apple
/// silicon, a signed char on Intel) from a receiver, selector and panel.
#[cfg(target_arch = "aarch64")]
const ACCEPTS_TYPES: &CStr = c"B@:@";
#[cfg(not(target_arch = "aarch64"))]
const ACCEPTS_TYPES: &CStr = c"c@:@";

thread_local! {
    /// What the panel shows; the panel lives on the main thread.
    static ITEMS: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
    /// The data source, made once the panel is first wanted.
    static SOURCE: RefCell<Option<Retained<Source>>> = const { RefCell::new(None) };
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; `Source` has no
    // `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "PhuxQuickLookSource"]
    struct Source;

    impl Source {
        #[unsafe(method(numberOfPreviewItemsInPreviewPanel:))]
        fn count(&self, _panel: *mut AnyObject) -> isize {
            ITEMS.with_borrow(|items| isize::try_from(items.len()).unwrap_or(0))
        }

        #[unsafe(method_id(previewPanel:previewItemAtIndex:))]
        fn item(&self, _panel: *mut AnyObject, index: isize) -> Option<Retained<AnyObject>> {
            file_url(index)
        }
    }
);

/// The file URL (a `QLPreviewItem`) of the item at `index`.
fn file_url(index: isize) -> Option<Retained<AnyObject>> {
    let path = ITEMS.with_borrow(|items| {
        usize::try_from(index)
            .ok()
            .and_then(|i| items.get(i).cloned())
    })?;
    let path = NSString::from_str(&path.to_string_lossy());
    // SAFETY: a class method taking an NSString, returning an NSURL.
    unsafe { msg_send![objc2::class!(NSURL), fileURLWithPath: &*path] }
}

impl Source {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(());
        // SAFETY: NSObject's designated initializer.
        unsafe { msg_send![super(this), init] }
    }
}

/// The shared panel, once Quartz has the class. `None` on a system
/// without Quick Look.
fn shared() -> Option<Retained<AnyObject>> {
    let class = AnyClass::get(c"QLPreviewPanel")?;
    // SAFETY: `sharedPreviewPanel` is a class method returning the panel.
    unsafe { msg_send![class, sharedPreviewPanel] }
}

/// Whether the panel is up now; asks without creating it.
pub(crate) fn showing() -> bool {
    let Some(class) = AnyClass::get(c"QLPreviewPanel") else {
        return false;
    };
    // SAFETY: a class method returning BOOL.
    let exists: bool = unsafe { msg_send![class, sharedPreviewPanelExists] };
    exists
        && shared().is_some_and(|panel| {
            // SAFETY: NSWindow's `isVisible`.
            unsafe { msg_send![&panel, isVisible] }
        })
}

/// Close the panel, as a second ⌘Y or space in Finder does.
pub(crate) fn close() {
    if let Some(panel) = shared() {
        // SAFETY: NSWindow's `orderOut:`, with no sender.
        let () = unsafe { msg_send![&panel, orderOut: std::ptr::null::<AnyObject>()] };
    }
    ITEMS.with_borrow_mut(Vec::clear);
}

/// Preview `paths` in the panel, showing it or changing what it shows.
/// False when the panel can't be had, so the caller can fall back.
pub(crate) fn show(paths: Vec<PathBuf>) -> bool {
    if paths.is_empty() || !install() {
        return false;
    }
    let Some(panel) = shared() else {
        return false;
    };
    ITEMS.with_borrow_mut(|items| *items = paths);
    // SAFETY: QLPreviewPanel's own methods; `updateController` makes it ask
    // the chain again, which now accepts.
    unsafe {
        let () = msg_send![&panel, updateController];
        let () = msg_send![&panel, reloadData];
        let () = msg_send![&panel, setCurrentPreviewItemIndex: 0_isize];
        let () = msg_send![&panel, makeKeyAndOrderFront: std::ptr::null::<AnyObject>()];
    }
    true
}

/// Teach winit's responders to answer the panel, once. False when a class
/// isn't there to teach.
fn install() -> bool {
    thread_local! {
        static INSTALLED: bool = add_controller_methods();
    }
    INSTALLED.with(|done| *done)
}

fn add_controller_methods() -> bool {
    let control_types = c"v@:@";
    let methods: [(Sel, Imp, &CStr); 3] = [
        (
            sel!(acceptsPreviewPanelControl:),
            // SAFETY: the IMP's real signature matches `accepts_types`;
            // the runtime calls it as such.
            unsafe {
                std::mem::transmute::<
                    unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> Bool,
                    Imp,
                >(accepts)
            },
            ACCEPTS_TYPES,
        ),
        (
            sel!(beginPreviewPanelControl:),
            // SAFETY: as above, with `control_types`.
            unsafe {
                std::mem::transmute::<
                    unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject),
                    Imp,
                >(begin)
            },
            control_types,
        ),
        (
            sel!(endPreviewPanelControl:),
            // SAFETY: as above.
            unsafe {
                std::mem::transmute::<
                    unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject),
                    Imp,
                >(end)
            },
            control_types,
        ),
    ];
    let mut any = false;
    for name in CONTROLLERS {
        let Some(class) = AnyClass::get(name) else {
            continue;
        };
        let class = std::ptr::from_ref(class).cast_mut();
        for (sel, imp, types) in methods {
            // SAFETY: a live class; a method the class lacks is added, and
            // one it has stays (class_addMethod refuses to replace).
            unsafe { objc2::ffi::class_addMethod(class, sel, imp, types.as_ptr()) };
        }
        any = true;
    }
    any
}

/// The chain's answer: only while there is something to preview, so the
/// panel never takes over another app's or a later preview's files.
unsafe extern "C-unwind" fn accepts(_: *mut AnyObject, _: Sel, _: *mut AnyObject) -> Bool {
    Bool::new(ITEMS.with_borrow(|items| !items.is_empty()))
}

unsafe extern "C-unwind" fn begin(_: *mut AnyObject, _: Sel, panel: *mut AnyObject) {
    let source = SOURCE.with_borrow_mut(|source| source.get_or_insert_with(Source::new).clone());
    // SAFETY: the panel passed in is live for the call; QLPreviewPanel's
    // `dataSource` is weak, and `SOURCE` keeps ours alive.
    unsafe {
        let () = msg_send![panel, setDataSource: &*source];
    }
}

unsafe extern "C-unwind" fn end(_: *mut AnyObject, _: Sel, panel: *mut AnyObject) {
    // SAFETY: as in `begin`.
    unsafe {
        let () = msg_send![panel, setDataSource: std::ptr::null::<AnyObject>()];
    }
    ITEMS.with_borrow_mut(Vec::clear);
}
