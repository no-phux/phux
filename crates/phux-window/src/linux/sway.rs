//! What sway is asked over its own socket: its windows, and its size.

use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};

use phux_resource::creator::Size;
use serde_json::Value;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::UnixStream;

const MAGIC: &[u8] = b"i3-ipc";
const RUN: u32 = 0;
const SUBSCRIBE: u32 = 2;
const TREE: u32 = 4;
/// The magic, a length and a kind.
const HEAD: usize = 14;
/// More than any tree of windows.
const MOST: usize = 16 * 1024 * 1024;

/// A window of a program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Window {
    /// Its number in sway.
    pub(crate) id: i64,
    /// The process that has it.
    pub(crate) pid: i64,
    pub(crate) title: String,
    /// The top left of what the program draws, in points.
    pub(crate) at: (i64, i64),
    /// The width and height of that, without a shadow.
    pub(crate) size: (i64, i64),
    pub(crate) is_focused: bool,
}

/// One sway.
#[derive(Debug, Clone)]
pub(crate) struct Sway {
    socket: PathBuf,
}

impl Sway {
    pub(crate) fn at(socket: &Path) -> Self {
        Self {
            socket: socket.to_owned(),
        }
    }

    async fn ask(&self, kind: u32, what: &str) -> Result<Value> {
        self.link(kind, what).await?.hear().await
    }

    async fn link(&self, kind: u32, what: &str) -> Result<Link> {
        let mut to = UnixStream::connect(&self.socket).await?;
        let length = u32::try_from(what.len()).map_err(Error::other)?;
        let head = [length.to_ne_bytes(), kind.to_ne_bytes()].concat();
        to.write_all(&[MAGIC, &head, what.as_bytes()].concat())
            .await?;
        let came = Vec::new();
        Ok(Link { to, came })
    }

    /// Be `size` large.
    pub(crate) async fn resize(&self, size: &Size) -> Result<()> {
        let scale = f64::from(size.scale.unwrap_or(100)) / 100.0;
        let (width, height) = (size.width, size.height);
        let what = format!("output * mode --custom {width}x{height}@60Hz scale {scale}");
        let done = self.ask(RUN, &what).await?;
        if done[0]["success"] == true {
            return Ok(());
        }
        let why = done[0]["error"].as_str().unwrap_or("sway said no");
        Err(Error::other(why.to_owned()))
    }

    /// Ask each window to close, as a person would.
    pub(crate) async fn close(&self) -> Result<()> {
        for window in self.windows().await? {
            let what = format!("[con_id={}] kill", window.id);
            self.ask(RUN, &what).await?;
        }
        Ok(())
    }

    /// The windows that are open.
    pub(crate) async fn windows(&self) -> Result<Vec<Window>> {
        let mut all = Vec::new();
        collect(&self.ask(TREE, "").await?, &mut all);
        Ok(all)
    }

    /// Hear of each change of a window, until sway ends.
    pub(crate) async fn changes(&self) -> Result<Changes> {
        let mut link = self.link(SUBSCRIBE, r#"["window"]"#).await?;
        link.hear().await?;
        Ok(Changes(link))
    }
}

/// What changes, one after another.
#[derive(Debug)]
pub(crate) struct Changes(Link);

impl Changes {
    /// Wait for the next. Being left half way loses nothing.
    pub(crate) async fn next(&mut self) -> Result<()> {
        self.0.hear().await.map(drop)
    }
}

/// A connection to sway.
#[derive(Debug)]
struct Link {
    to: UnixStream,
    /// What came and was not heard yet.
    came: Vec<u8>,
}

impl Link {
    /// Wait for what sway says next. Being left half way loses nothing.
    async fn hear(&mut self) -> Result<Value> {
        loop {
            if let Some(end) = whole(&self.came)? {
                let said = serde_json::from_slice(&self.came[HEAD..end])?;
                self.came.drain(..end);
                return Ok(said);
            }
            if self.to.read_buf(&mut self.came).await? == 0 {
                return Err(ErrorKind::UnexpectedEof.into());
            }
        }
    }
}

/// Where the first message in `came` ends, once all of it is there.
fn whole(came: &[u8]) -> Result<Option<usize>> {
    let Some(head) = came.first_chunk::<HEAD>() else {
        return Ok(None);
    };
    let (magic, rest) = head.split_at(MAGIC.len());
    let length = rest.first_chunk().map(|length| u32::from_ne_bytes(*length));
    let length = length.and_then(|length| usize::try_from(length).ok());
    let length = length.filter(|length| magic == MAGIC && *length <= MOST);
    let end = HEAD + length.ok_or(ErrorKind::InvalidData)?;
    Ok((came.len() >= end).then_some(end))
}

fn collect(node: &Value, all: &mut Vec<Window>) {
    // Only a window has one.
    if let (Some(id), Some(pid)) = (node["id"].as_i64(), node["pid"].as_i64()) {
        let place = |of: &str, side: &str| node[of][side].as_i64().unwrap_or(0);
        all.push(Window {
            id,
            pid,
            title: node["name"].as_str().unwrap_or_default().to_owned(),
            at: (
                place("rect", "x") + place("window_rect", "x"),
                place("rect", "y") + place("window_rect", "y"),
            ),
            size: (
                place("window_rect", "width"),
                place("window_rect", "height"),
            ),
            is_focused: node["focused"] == true,
        });
    }
    for inner in ["nodes", "floating_nodes"] {
        for node in node[inner].as_array().into_iter().flatten() {
            collect(node, all);
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Window, collect};

    #[test]
    fn a_window_is_found_wherever_it_is() {
        let window = |id: i64, focused: bool| {
            json!({
                "id": id, "pid": 3, "name": "One", "focused": focused,
                "rect": {"x": 100, "y": 50}, "window_rect": {"x": 2, "y": 0, "width": 90, "height": 40},
            })
        };
        let tree = json!({"type": "root", "nodes": [{"type": "output", "nodes": [
            {"type": "workspace", "nodes": [window(7, false)], "floating_nodes": [window(8, true)]},
        ]}]});
        let mut all = Vec::new();
        collect(&tree, &mut all);
        let one = |id, is_focused| Window {
            id,
            pid: 3,
            title: "One".to_owned(),
            at: (102, 50),
            size: (90, 40),
            is_focused,
        };
        assert_eq!(all, [one(7, false), one(8, true)]);
    }
}
