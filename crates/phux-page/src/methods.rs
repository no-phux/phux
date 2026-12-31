//! What can be asked of a page by name.

use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use phux_core::block::Opaque;
use phux_protocol::v2::host::JSON;
use phux_resource::creator::{Call, CallFailed, Rows, Size};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::time::{sleep, timeout};

use crate::address::address;
use crate::declare::{FORMAT, PNG};
use crate::keys;
use crate::page::dense;
use crate::tools::Tools;

/// Places that a drag goes through.
const STEPS: u32 = 8;

/// What Chromium says of a picture that it began of a page it then replaced.
/// Or it never says anything, and the next picture comes at once.
const SWAPPED: &str = "Not attached to an active page";
const SWAPS: u32 = 10;
const AFTER_A_SWAP: Duration = Duration::from_millis(100);
const DRAWS_WITHIN: Duration = Duration::from_secs(1);

/// What is marked: in a field, or anywhere else on the page.
const MARKED: &str = "(() => { const e = document.activeElement; \
    if (e && typeof e.selectionStart === 'number' && e.selectionEnd > e.selectionStart) \
    return e.value.slice(e.selectionStart, e.selectionEnd); return String(getSelection()); })()";

#[derive(Deserialize)]
struct Address {
    url: String,
}

#[derive(Deserialize)]
struct Text {
    text: String,
}

#[derive(Deserialize)]
struct Named {
    key: String,
}

#[derive(Deserialize)]
struct By {
    dx: f64,
    dy: f64,
    /// Where the pointer is; the middle when it is nowhere.
    x: Option<f64>,
    y: Option<f64>,
}

#[derive(Deserialize)]
struct At {
    x: Option<f64>,
    y: Option<f64>,
    /// An element of the tree, by its `nodeId` there.
    node: Option<String>,
}

#[derive(Deserialize)]
struct Drag {
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
}

pub(crate) fn args<T: DeserializeOwned>(call: &Call) -> Result<T, CallFailed> {
    // Who has nothing to say may say nothing.
    let bytes: &[u8] = if call.args.bytes.is_empty() {
        b"{}"
    } else {
        &call.args.bytes
    };
    serde_json::from_slice(bytes).map_err(|why| refused(why.to_string()))
}

pub(crate) const fn refused(why: String) -> CallFailed {
    CallFailed::Refused { why }
}

pub(crate) const fn failed(why: String) -> CallFailed {
    CallFailed::Failed { why }
}

pub(crate) fn answer(value: &Value) -> Opaque {
    Opaque {
        format: FORMAT.into(),
        bytes: value.to_string().into_bytes().into(),
    }
}

/// The rows that a search asked for.
pub(crate) fn rows(all: &Rows, up: u32) -> Result<Opaque, CallFailed> {
    let bytes = serde_json::to_vec(&all.block(up)).map_err(|why| failed(why.to_string()))?;
    Ok(Opaque {
        format: JSON.into(),
        bytes: bytes.into(),
    })
}

/// Do what `call` names. Its places are in pixels of the page as it is shown.
pub(crate) async fn carry_out(
    tools: &Tools,
    size: &Size,
    call: &Call,
) -> Result<Opaque, CallFailed> {
    let dense = dense(size);
    let ask = async |method: &str, params: Value| tools.ask(method, params).await.map_err(failed);
    let mut all = Vec::new();
    match call.method.as_str() {
        "look" => {
            let picture = draw(tools, "png").await.map_err(failed)?;
            return Ok(Opaque {
                format: PNG.into(),
                bytes: picture.into(),
            });
        }
        "tree" => {
            let tree = ask("Accessibility.getFullAXTree", json!({})).await?;
            return Ok(answer(&tree));
        }
        "copy" => {
            let marked = json!({"expression": MARKED, "returnByValue": true});
            let marked = ask("Runtime.evaluate", marked).await?;
            return Ok(answer(&json!({"text": marked["result"]["value"]})));
        }
        "navigate" => {
            let Address { url } = args(call)?;
            let url = address(&url).map_err(refused)?;
            let went = ask("Page.navigate", json!({"url": url})).await?;
            if let Some(why) = went["errorText"].as_str().filter(|why| !why.is_empty()) {
                return Err(failed(why.to_owned()));
            }
        }
        "back" => go(tools, -1).await?,
        "forward" => go(tools, 1).await?,
        "reload" => all.push(("Page.reload", json!({}))),
        "type" | "paste" => {
            let Text { text } = args(call)?;
            all.push(("Input.insertText", json!({"text": text})));
        }
        "key" => {
            let Named { key } = args(call)?;
            all = keys::named(&key).map_err(refused)?;
        }
        "scroll" => {
            let By { dx, dy, x, y } = args(call)?;
            let middle = [size.width, size.height].map(|side| f64::from(side) / 2.0);
            let at = (
                x.unwrap_or(middle[0]) / dense,
                y.unwrap_or(middle[1]) / dense,
            );
            let by = (dx / dense, dy / dense);
            all.push(keys::wheel(at, by, 0));
        }
        "click" => all = clicks(tools, dense, args(call)?).await?,
        "drag" => all = drags(dense, &args(call)?),
        other => return Err(refused(format!("a page has no {other}"))),
    }
    for (method, params) in all {
        ask(method, params).await?;
    }
    Ok(answer(&json!({})))
}

/// A picture of the page as it is now, though nobody looks.
pub(crate) async fn draw(tools: &Tools, kind: &str) -> Result<Vec<u8>, String> {
    let mut how = json!({"format": kind});
    if kind == "jpeg" {
        how["quality"] = json!(80);
    }
    let (mut swaps, mut within) = (0, DRAWS_WITHIN);
    let drawn = loop {
        let asked = tools.ask("Page.captureScreenshot", how.clone());
        match timeout(within, asked).await {
            Ok(Err(why)) if why == SWAPPED && swaps < SWAPS => {
                swaps += 1;
                sleep(AFTER_A_SWAP).await;
            }
            Ok(drawn) => break drawn?,
            // A large page may need more than that.
            Err(_) => within *= 2,
        }
    };
    let drawn = drawn["data"].as_str().unwrap_or_default();
    STANDARD.decode(drawn).map_err(|why| why.to_string())
}

/// So many steps through where the page has been.
async fn go(tools: &Tools, by: i64) -> Result<(), CallFailed> {
    let been = tools.ask("Page.getNavigationHistory", json!({})).await;
    let been = been.map_err(failed)?;
    let to = been["currentIndex"].as_i64().unwrap_or(0) + by;
    let entry = usize::try_from(to)
        .ok()
        .map(|to| &been["entries"][to]["id"]);
    let Some(entry) = entry.filter(|entry| !entry.is_null()) else {
        return Err(refused("there is no such page to go to".to_owned()));
    };
    let went = tools.ask("Page.navigateToHistoryEntry", json!({"entryId": entry}));
    went.await.map_err(failed).map(|_| ())
}

fn pointer(kind: &str, (x, y): (f64, f64), buttons: u32) -> (&'static str, Value) {
    let times = u32::from(kind != "mouseMoved");
    let said = json!({
        "type": kind, "x": x, "y": y, "button": "left", "buttons": buttons,
        "clickCount": times,
    });
    ("Input.dispatchMouseEvent", said)
}

async fn clicks(tools: &Tools, dense: f64, at: At) -> Result<keys::Asks, CallFailed> {
    let place = match (at.x, at.y, at.node) {
        (Some(x), Some(y), None) => (x / dense, y / dense),
        (None, None, Some(node)) => middle_of(tools, &node).await.map_err(failed)?,
        _ => return Err(refused("say either x and y or a node".to_owned())),
    };
    // A page may show what is there only once the pointer is.
    Ok(vec![
        pointer("mouseMoved", place, 0),
        pointer("mousePressed", place, 1),
        pointer("mouseReleased", place, 0),
    ])
}

fn drags(dense: f64, drag: &Drag) -> keys::Asks {
    let (x1, y1) = (drag.x1 / dense, drag.y1 / dense);
    let (dx, dy) = (drag.x2 / dense - x1, drag.y2 / dense - y1);
    let mut all = vec![pointer("mousePressed", (x1, y1), 1)];
    for step in 1..=STEPS {
        let part = f64::from(step) / f64::from(STEPS);
        all.push(pointer(
            "mouseMoved",
            (dx.mul_add(part, x1), dy.mul_add(part, y1)),
            1,
        ));
    }
    all.push(pointer("mouseReleased", (x1 + dx, y1 + dy), 0));
    all
}

/// Bring an element into view, and say where its middle is.
async fn middle_of(tools: &Tools, node: &str) -> Result<(f64, f64), String> {
    let tree = tools.ask("Accessibility.getFullAXTree", json!({})).await?;
    let mut nodes = tree["nodes"].as_array().into_iter().flatten();
    let found = nodes.find(|one| one["nodeId"] == node);
    let element = found.map(|one| &one["backendDOMNodeId"]);
    let element = element.filter(|element| !element.is_null());
    let of = json!({"backendNodeId": element.ok_or("there is no such node now")?});
    tools.ask("DOM.scrollIntoViewIfNeeded", of.clone()).await?;
    let shape = tools.ask("DOM.getBoxModel", of).await?;
    let corners = shape["model"]["content"].as_array().into_iter().flatten();
    let corners: Vec<f64> = corners.filter_map(Value::as_f64).collect();
    let [ax, ay, bx, by, cx, cy, dx, dy] = corners[..] else {
        return Err("that node is not shown".to_owned());
    };
    Ok(((ax + bx + cx + dx) / 4.0, (ay + by + cy + dy) / 4.0))
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};

    use super::*;

    /// It is silent, then it refuses, then it draws.
    #[tokio::test]
    async fn a_picture_that_was_lost_is_asked_for_again() -> Result<(), Box<dyn Error>> {
        let (browser, us) = tokio::io::duplex(1024);
        let (from, to) = tokio::io::split(us);
        let answers = [
            None,
            Some(json!({"error": {"message": SWAPPED}})),
            Some(json!({"result": {"data": STANDARD.encode("drawn")}})),
        ];
        let browser = async move {
            let mut browser = BufReader::new(browser);
            for answer in answers {
                let mut asked = Vec::new();
                browser.read_until(0, &mut asked).await?;
                asked.pop();
                let asked: Value = serde_json::from_slice(&asked)?;
                assert_eq!(asked["method"], "Page.captureScreenshot");
                let Some(mut answer) = answer else { continue };
                answer["id"] = asked["id"].clone();
                let answer = format!("{answer}\0");
                browser.write_all(answer.as_bytes()).await?;
            }
            Ok::<_, Box<dyn Error>>(browser)
        };
        let here = tokio::task::LocalSet::new();
        let drawn = here.run_until(async {
            let (tools, _events) = Tools::new(to, from);
            tokio::join!(draw(&tools, "png"), browser)
        });
        let (drawn, browser) = drawn.await;
        drop(browser?);
        assert_eq!(drawn?, b"drawn");
        Ok(())
    }

    #[test]
    fn a_drag_goes_all_the_way_with_the_button_held() {
        let all = drags(
            2.0,
            &Drag {
                x1: 0.0,
                y1: 0.0,
                x2: 64.0,
                y2: 0.0,
            },
        );
        let at: Vec<_> = all.iter().map(|(_, said)| said["x"].as_f64()).collect();
        let ends = [at[0], at[4], at[8], at[9]];
        assert_eq!(ends, [0.0, 16.0, 32.0, 32.0].map(Some));
        assert_eq!(
            (&all[8].1["buttons"], &all[9].1["buttons"]),
            (&1.into(), &0.into())
        );
    }
}
