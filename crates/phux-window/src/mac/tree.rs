//! What is in the windows of a program, by role and name, for whoever cannot see
//! them: macOS's accessibility.

use std::io::{Error, Result};

use accessibility::{AXAttribute, AXUIElement, AXUIElementAttributes as _};
use core_foundation::base::CFType;
use core_foundation::boolean::CFBoolean;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use serde_json::{Map, Value};

use super::allowed;

/// More than anybody reads.
const MOST: usize = 20_000;
/// No program nests deeper than this on purpose.
const DEEPEST: usize = 60;

/// Left, top, width and height, in points of the desktop.
type Frame = [f64; 4];

/// The tree of a program. Its frames are in pixels of the picture of the window
/// that is at `corner`, with `scale` pixels to a point.
pub(crate) fn read(pid: i32, corner: (f64, f64), scale: f64) -> Result<Value> {
    allowed::acts().map_err(Error::other)?;
    let reading = Reading { corner, scale };
    let mut left = MOST;
    let root = AXUIElement::application(pid);
    let tree = reading.node(&root, "0", DEEPEST, &mut left);
    tree.ok_or_else(|| Error::other("the program does not say what it shows"))
}

/// Press what has this id, or say where on the desktop its middle is.
pub(crate) fn press(pid: i32, id: &str) -> Result<Option<(f64, f64)>> {
    allowed::acts().map_err(Error::other)?;
    let gone = || Error::other("that is no longer there; read the tree again");
    let node = found(pid, id).ok_or_else(gone)?;
    if node
        .perform_action(&CFString::from_static_string("AXPress"))
        .is_ok()
    {
        return Ok(None);
    }
    let [x, y, width, height] = frame(&node).ok_or_else(gone)?;
    Ok(Some((x + width / 2.0, y + height / 2.0)))
}

/// An id is the way there from the program: which child, and of it which.
fn found(pid: i32, id: &str) -> Option<AXUIElement> {
    let mut way = id.split('.');
    (way.next()? == "0").then_some(())?;
    way.try_fold(AXUIElement::application(pid), |at, child| {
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
