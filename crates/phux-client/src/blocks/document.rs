//! What 1.x calls a document: a picture that a person can act in, or a tree of
//! what is in it. On 2.0 it is a block whose creator declares methods with
//! these names, whatever it is.

use phux_protocol::v2 as wire;
use phux_protocol::wire::frame::DocumentInput;
use serde_json::{Value, json};

use super::link::{Link, LinkError};

/// How arguments and answers are written.
const FORMAT: &str = "application/json";
/// The method that gives a picture of a block as it is now.
pub const LOOK: &str = "look";
/// The method that gives its accessibility tree.
pub const TREE: &str = "tree";
/// The method that gives the text that is marked in it.
pub const COPY: &str = "copy";

/// The method that does it, and its arguments. `None` for what only the
/// program behind a 1.x document says.
fn method(input: &DocumentInput) -> Option<(&'static str, Value)> {
    Some(match input {
        DocumentInput::Navigate { url } => ("navigate", json!({"url": url})),
        DocumentInput::Click { x, y } => ("click", json!({"x": x, "y": y})),
        DocumentInput::Activate { node } => ("click", json!({"node": node})),
        DocumentInput::Drag { from, to } => {
            let drag = json!({"x1": from.0, "y1": from.1, "x2": to.0, "y2": to.1});
            ("drag", drag)
        }
        DocumentInput::Type { text } => ("type", json!({"text": text})),
        DocumentInput::Paste { text, .. } => ("paste", json!({"text": text})),
        DocumentInput::Key { key } => ("key", json!({"key": key.name()})),
        DocumentInput::Scroll { dx, dy } => ("scroll", json!({"dx": dx, "dy": dy})),
        _ => return None,
    })
}

impl Link {
    /// Act in a block as in a document.
    ///
    /// # Errors
    ///
    /// [`LinkError`]. The server refuses what the block does not declare.
    pub async fn act_in(
        &mut self,
        block: wire::BlockRef,
        input: &DocumentInput,
    ) -> Result<(), LinkError> {
        let Some((name, args)) = method(input) else {
            let why = format!("{input:?} is nothing to ask a block");
            return Err(LinkError::Nonsense(why));
        };
        let args = wire::Opaque::new(FORMAT, args.to_string().into_bytes());
        self.call_block(block, name, args, false).await.map(|_| ())
    }

    /// Read [`LOOK`], [`TREE`] or [`COPY`] from a block, as true as it is now.
    ///
    /// # Errors
    ///
    /// [`LinkError`].
    pub async fn read_named(
        &mut self,
        block: wire::BlockRef,
        name: &str,
    ) -> Result<wire::Opaque, LinkError> {
        let args = wire::Opaque::new(FORMAT, b"{}".to_vec());
        self.read_block(block, name, args).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_person_does_in_a_document_has_a_name() {
        let drag = DocumentInput::Drag {
            from: (1, 2),
            to: (3, 4),
        };
        let args = json!({"x1": 1, "y1": 2, "x2": 3, "y2": 4});
        assert_eq!(method(&drag), Some(("drag", args)));
        let node = "7".to_owned();
        let press = method(&DocumentInput::Activate { node });
        assert_eq!(press, Some(("click", json!({"node": "7"}))));
        assert_eq!(method(&DocumentInput::SelectAll), None);
    }
}
