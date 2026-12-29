//! The windows that are open on this Mac.

use objc2_core_foundation::{
    CFArray, CFDictionary, CFNumber, CFRetained, CFString, CFType, CGRect, ConcreteType,
};
use objc2_core_graphics::{
    CGRectMakeWithDictionaryRepresentation, CGWindowListCopyWindowInfo, CGWindowListOption,
    kCGNullWindowID, kCGWindowAlpha, kCGWindowBounds, kCGWindowLayer, kCGWindowName,
    kCGWindowNumber, kCGWindowOwnerName, kCGWindowOwnerPID,
};

/// A window, in points of the whole desktop.
#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    /// What macOS calls it, for as long as it is there.
    pub id: u32,
    /// Whose it is.
    pub pid: i32,
    /// What that program is called.
    pub program: String,
    /// Its title, which macOS says only to who may see the screen.
    pub title: String,
    /// Where its left side is.
    pub x: f64,
    /// Where its upper side is.
    pub y: f64,
    /// How wide it is.
    pub width: f64,
    /// How high it is.
    pub height: f64,
}

/// A title bar is this high. What is lower is no window to a person: while macOS
/// films one it lays a sign over its buttons, which it says is a window of the same
/// program.
const LOWEST: f64 = 28.0;

type Said = CFDictionary<CFString, CFType>;

fn list(which: CGWindowListOption) -> Option<CFRetained<CFArray<Said>>> {
    let list = CGWindowListCopyWindowInfo(which, kCGNullWindowID)?;
    // SAFETY: it is documented to be dictionaries whose keys are strings, and what
    // is in them is only taken for what it says it is.
    Some(unsafe { CFRetained::cast_unchecked(list) })
}

fn value<T: ConcreteType>(of: &Said, key: &CFString) -> Option<CFRetained<T>> {
    of.get(key)?.downcast().ok()
}

fn read(said: &Said) -> Option<Window> {
    // SAFETY: these are constants of macOS.
    let [number, owner, layer, alpha, bounds, program, title] = unsafe {
        [
            kCGWindowNumber,
            kCGWindowOwnerPID,
            kCGWindowLayer,
            kCGWindowAlpha,
            kCGWindowBounds,
            kCGWindowOwnerName,
            kCGWindowName,
        ]
    };
    let count = |key| value::<CFNumber>(said, key)?.as_i64();
    let text = |key| value::<CFString>(said, key).map(|text| text.to_string());
    // Menus, the Dock and the like are in other layers.
    let is_plain = count(layer)? == 0;
    let is_clear = value::<CFNumber>(said, alpha).and_then(|alpha| alpha.as_f64()) == Some(0.0);
    (is_plain && !is_clear).then_some(())?;
    let place = value::<CFDictionary>(said, bounds)?;
    let mut at = CGRect::default();
    // SAFETY: a dictionary that is not a rectangle is refused, and `at` is ours.
    unsafe { CGRectMakeWithDictionaryRepresentation(Some(&place), &raw mut at) }.then_some(())?;
    (at.size.height >= LOWEST).then_some(())?;
    Some(Window {
        id: count(number)?.try_into().ok()?,
        pid: count(owner)?.try_into().ok()?,
        program: text(program).unwrap_or_default(),
        title: text(title).unwrap_or_default(),
        x: at.origin.x,
        y: at.origin.y,
        width: at.size.width,
        height: at.size.height,
    })
}

/// The windows that are seen now, the front one first. Those that are minimized or
/// on another space are not.
#[must_use]
pub fn windows() -> Vec<Window> {
    let seen = CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
    let all = list(seen);
    all.iter()
        .flat_map(|all| all.iter())
        .filter_map(|said| read(&said))
        .collect()
}

/// Whether the window that macOS calls `id` is there, seen or not.
#[must_use]
pub fn is_open(id: u32) -> bool {
    let all = list(CGWindowListOption::OptionAll);
    // SAFETY: a constant of macOS.
    let number = unsafe { kCGWindowNumber };
    let is_it = |said: CFRetained<Said>| {
        let its = value::<CFNumber>(&said, number).and_then(|its| its.as_i64());
        its == Some(id.into())
    };
    all.iter().flat_map(|all| all.iter()).any(is_it)
}
