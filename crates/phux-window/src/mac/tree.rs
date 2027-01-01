//! What is in the windows of a program, by role and name, for whoever cannot see
//! them: macOS's accessibility.

use std::io::{Error, Result};

use accessibility::{AXAttribute, AXUIElement, AXUIElementAttributes as _};
use accessibility_sys::kAXErrorInvalidUIElement;
use core_foundation::base::CFType;
use core_foundation::boolean::CFBoolean;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use phux_screen::Window;
use serde_json::{Map, Value};

use super::allowed;

/// More than anybody reads.
const MOST: usize = 20_000;
/// No program nests deeper than this on purpose.
const DEEPEST: usize = 60;

/// Left, top, width and height, in points of the desktop.
type Frame = [f64; 4];

/// What a tree begins with.
#[derive(Debug, Clone)]
pub(crate) enum Root {
    /// All of a program.
    Program(i32),
    /// This window, and nothing else of its program.
    Window(Window),
}

impl Root {
    fn node(&self) -> Result<AXUIElement> {
        match self {
            Self::Program(pid) => Ok(AXUIElement::application(*pid)),
            Self::Window(window) => element(window),
        }
    }
}

fn is_at(one: &AXUIElement, window: &Window) -> bool {
    let of = [window.x, window.y, window.width, window.height];
    frame(one).is_some_and(|at| at.iter().zip(of).all(|(a, b)| (a - b).abs() < 1.0))
}

/// The accessible one of `window`. macOS says of neither which the other is, so it
/// is the one with that title, and of several or none the one with that frame, which
/// is another for a moment while a window opens. Another one is never taken for it.
fn element(window: &Window) -> Result<AXUIElement> {
    let is_named = |one: &AXUIElement| {
        !window.title.is_empty()
            && one
                .title()
                .is_ok_and(|title| title == window.title.as_str())
    };
    let all = AXUIElement::application(window.pid).windows();
    let all = all.map_err(|_| Error::other("the program does not say what windows it has"))?;
    let mut found: Vec<_> = all.iter().filter(|one| is_named(one)).collect();
    if found.is_empty() {
        found.extend(all.iter());
    }
    if found.len() > 1 || !found.iter().all(|one| is_named(one)) {
        found.retain(|one| is_at(one, window));
    }
    match &*found {
        [one] => Ok((*one).clone()),
        [] => Err(Error::other(
            "the program does not say what is in that window",
        )),
        _ => Err(Error::other("another window has the same place and title")),
    }
}

/// Lay it over all other windows of its program.
pub(crate) fn raise(window: &Window) -> Result<()> {
    let raised = element(window)?.perform_action(&CFString::from_static_string("AXRaise"));
    raised.map_err(|_| Error::other("the window does not come to the front"))
}

/// Holds on to a window, to hear that it was closed. Some programs keep a window
/// that was, and macOS lists it as it does one that is minimized or on another
/// space; but what was held of it is no longer valid.
pub(crate) struct Held(Option<AXUIElement>);

impl Held {
    pub(crate) fn of(window: &Window) -> Self {
        Self(element(window).ok())
    }

    pub(crate) fn is_closed(&self) -> bool {
        let role = self.0.as_ref().map(AXUIElement::role);
        matches!(role, Some(Err(accessibility::Error::Ax(why))) if why == kAXErrorInvalidUIElement)
    }
}

/// Whether `one` is a dialog that hangs on `window`.
pub(crate) fn hangs(one: &Window, window: &Window) -> bool {
    let is_it =
        |child: &AXUIElement| child.role().is_ok_and(|role| role == "AXSheet") && is_at(child, one);
    let on = element(window).and_then(|on| on.children().map_err(Error::other));
    on.is_ok_and(|children| children.iter().any(|child| is_it(&child)))
}

/// Whether a dialog that hangs on a window of that program takes what is typed.
pub(crate) fn is_asking(pid: i32) -> bool {
    let takes = AXUIElement::application(pid).focused_window();
    takes.is_ok_and(|takes| takes.role().is_ok_and(|role| role == "AXSheet"))
}

/// Whether what is typed into that program goes to `window`, or to a dialog on it.
pub(crate) fn takes_keys(window: &Window) -> Result<bool> {
    let takes = AXUIElement::application(window.pid).focused_window();
    let Ok(takes) = takes else {
        return Ok(false);
    };
    let window = element(window)?;
    Ok(takes == window || takes.parent().is_ok_and(|parent| parent == window))
}

/// The tree of that. Its frames are in pixels of the picture of the window that is
/// at `corner`, with `scale` pixels to a point.
pub(crate) fn read(root: &Root, corner: (f64, f64), scale: f64) -> Result<Value> {
    allowed::acts().map_err(Error::other)?;
    let reading = Reading { corner, scale };
    let mut left = MOST;
    let tree = reading.node(&root.node()?, "0", DEEPEST, &mut left);
    tree.ok_or_else(|| Error::other("the program does not say what it shows"))
}

/// Press what has this id, or say where on the desktop its middle is.
pub(crate) fn press(root: &Root, id: &str) -> Result<Option<(f64, f64)>> {
    allowed::acts().map_err(Error::other)?;
    let gone = || Error::other("that is no longer there; read the tree again");
    let node = found(root.node()?, id).ok_or_else(gone)?;
    if node
        .perform_action(&CFString::from_static_string("AXPress"))
        .is_ok()
    {
        return Ok(None);
    }
    let [x, y, width, height] = frame(&node).ok_or_else(gone)?;
    Ok(Some((x + width / 2.0, y + height / 2.0)))
}

/// An id is the way there from the root: which child, and of it which.
fn found(root: AXUIElement, id: &str) -> Option<AXUIElement> {
    let mut way = id.split('.');
    (way.next()? == "0").then_some(())?;
    way.try_fold(root, |at, child| {
        let child = at.children().ok()?.get(child.parse().ok()?)?.clone();
        Some(child)
    })
}

struct Reading {
    corner: (f64, f64),
    scale: f64,
}

impl Reading {
    fn node(&self, at: &AXUIElement, id: &str, deep: usize, left: &mut usize) -> Option<Value> {
        *left = left.checked_sub(1)?;
        let mut node = Map::new();
        node.insert("id".to_owned(), id.into());
        node.insert("role".to_owned(), at.role().ok()?.to_string().into());
        let texts = [
            ("title", at.title().ok().map(|text| text.to_string())),
            (
                "description",
                at.description().ok().map(|text| text.to_string()),
            ),
            ("value", at.value().ok().and_then(|value| text_of(&value))),
        ];
        for (name, text) in texts {
            if let Some(text) = text.filter(|text| !text.is_empty()) {
                node.insert(name.to_owned(), text.into());
            }
        }
        if let Some([x, y, width, height]) = frame(at) {
            let (left, top) = self.corner;
            let frame = [x - left, y - top, width, height].map(|side| (side * self.scale).round());
            node.insert("frame".to_owned(), frame.to_vec().into());
        }
        if let Some(children) = at.children().ok().filter(|_| deep > 0) {
            let children = children.iter().enumerate();
            let children: Vec<_> = children
                .filter_map(|(at, child)| self.node(&child, &format!("{id}.{at}"), deep - 1, left))
                .collect();
            if !children.is_empty() {
                node.insert("children".to_owned(), children.into());
            }
        }
        Some(node.into())
    }
}

fn frame(at: &AXUIElement) -> Option<Frame> {
    let says = |name: &'static str| {
        let attribute = AXAttribute::new(&CFString::from_static_string(name));
        at.attribute(&attribute)
            .ok()
            .map(|value| format!("{value:?}"))
    };
    let (x, y) = pair(&says("AXPosition")?, "x:", "y:")?;
    let (width, height) = pair(&says("AXSize")?, "w:", "h:")?;
    Some([x, y, width, height])
}

/// The two numbers after `a` and `b` in what macOS says of a place or a size:
/// `{value = x:12.000000 y:30.000000 type = kAXValueCGPointType}`. To read them
/// from the value itself takes code that the compiler cannot check.
fn pair(said: &str, a: &str, b: &str) -> Option<(f64, f64)> {
    let after = |name: &str| {
        let (_, rest) = said.split_once(name)?;
        rest.split_whitespace().next()?.parse().ok()
    };
    Some((after(a)?, after(b)?))
}

fn text_of(value: &CFType) -> Option<String> {
    if let Some(text) = value.downcast::<CFString>() {
        return Some(text.to_string());
    }
    if let Some(number) = value.downcast::<CFNumber>() {
        return number.to_f64().map(|number| number.to_string());
    }
    let flag = value.downcast::<CFBoolean>()?;
    Some(bool::from(flag).to_string())
}

#[cfg(test)]
mod tests {
    use super::pair;

    #[test]
    fn what_macos_says_of_a_place_is_read() {
        let place = "<AXValue 0x1> {value = x:-12.500000 y:30.000000 type = kAXValueCGPointType}";
        assert_eq!(pair(place, "x:", "y:"), Some((-12.5, 30.0)));
        let size = "<AXValue 0x6> {value = w:800.000000 h:22.000000 type = kAXValueCGSizeType}";
        assert_eq!(pair(size, "w:", "h:"), Some((800.0, 22.0)));
        assert_eq!(pair("<AXValue> {value = 7}", "x:", "y:"), None);
    }
}
