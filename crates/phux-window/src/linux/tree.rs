//! What is in the windows of a screen, by role and name, for whoever cannot see
//! them.
//!
//! Programs say it on a bus of their own (AT-SPI), which the bus of the screen
//! knows. All on it is on this screen.

use std::future::Future;
use std::pin::Pin;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{Map, Value, json};
use tokio::sync::OnceCell;
use zbus::connection::Builder;
use zbus::wire::{DynamicDeserialize, DynamicType};
use zbus::{Connection, OwnedObjectPath, OwnedVariant, Result};

use super::sway::Window;

/// Something on the bus: who has it, and which of theirs it is.
type At = (String, OwnedObjectPath);
/// Left, top, width and height.
type Frame = (i32, i32, i32, i32);

const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const ACTION: &str = "org.a11y.atspi.Action";
const COMPONENT: &str = "org.a11y.atspi.Component";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const ROOT: &str = "/org/a11y/atspi/accessible/root";
/// One that is nothing.
const NULL: &str = "/org/a11y/atspi/null";
/// A frame is asked for from the corner of its window: under Wayland no program
/// knows where on the screen that is.
const IN_WINDOW: u32 = 1;

/// A program that hangs is left out.
const ANSWERS_WITHIN: Duration = Duration::from_secs(3);
/// More than anybody reads.
const MOST: usize = 20_000;
/// A program may say that something is in itself.
const DEEPEST: usize = 60;
const TAKES: Duration = Duration::from_secs(15);

/// How many pixels of the picture there are to a point of a window.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Dense {
    /// Pixels of the screen, in percent.
    pub(crate) scale: u16,
    /// The picture has one pixel of so many of the screen's.
    pub(crate) every: u32,
}

/// The bus of one screen.
#[derive(Debug)]
pub(crate) struct Tree {
    /// Where the bus is that knows it.
    knows: String,
    link: OnceCell<Connection>,
}

/// One reading of it.
struct Reading<'a> {
    link: &'a Connection,
    dense: Dense,
    left: usize,
    ends: Instant,
}

impl Tree {
    pub(crate) fn new(knows: String) -> Self {
        let link = OnceCell::new();
        Self { knows, link }
    }

    async fn link(&self) -> Result<&Connection> {
        let joins = || async {
            let knows = Builder::address(&*self.knows).method_timeout(ANSWERS_WITHIN);
            let knows = knows.build().await?;
            let bus = "org.a11y.Bus";
            let at = "/org/a11y/bus";
            let asked = knows.call_method(Some(bus), at, Some(bus), "GetAddress", &());
            let address: String = asked.await?.body().deserialize()?;
            let link = Builder::address(&*address).method_timeout(ANSWERS_WITHIN);
            link.build().await
        };
        self.link.get_or_try_init(joins).await
    }

    /// All of it. `id` names one to press, and `frame` is where it is in the
    /// picture.
    pub(crate) async fn read(&self, windows: &[Window], dense: Dense) -> Result<Value> {
        let link = self.link().await?;
        let mut reading = Reading {
            link,
            dense,
            left: MOST,
            ends: Instant::now() + TAKES,
        };
        let registry = ("org.a11y.atspi.Registry".to_owned(), path(ROOT)?);
        let programs: Vec<At> = call(link, &registry, ACCESSIBLE, "GetChildren", &()).await?;
        let mut children = Vec::new();
        for program in programs {
            let theirs = theirs(link, &program, windows).await;
            children.extend(reading.program(&program, &theirs).await);
        }
        Ok(json!({"id": "screen", "role": "screen", "children": children}))
    }

    /// Press what `id` names, as its program does it. Where that does nothing,
    /// this says where in the picture it is.
    pub(crate) async fn press(
        &self,
        id: &str,
        windows: &[Window],
        dense: Dense,
    ) -> Result<Option<(f64, f64)>> {
        let link = self.link().await?;
        let at = named(id)?;
        let done: Result<bool> = call(link, &at, ACTION, "DoAction", &(0_i32,)).await;
        if matches!(done, Ok(true)) {
            return Ok(None);
        }
        let frame = call(link, &at, COMPONENT, "GetExtents", &(IN_WINDOW,)).await?;
        let theirs = theirs(link, &at, windows).await;
        let window = theirs.iter().find(|window| window.is_focused);
        let window = window.or_else(|| theirs.first()).copied();
        let frame = in_picture(frame, window, dense);
        let [x, y, width, height] = frame.map(|side| i32::try_from(side).map_or(0.0, f64::from));
        Ok(Some((x + width / 2.0, y + height / 2.0)))
    }
}

impl Reading<'_> {
    /// A program, with each of its windows where sway put it.
    async fn program(&mut self, at: &At, theirs: &[&Window]) -> Option<Value> {
        let (mut said, children) = self.one(at, None).await?;
        let mut all = Vec::new();
        for child in &children {
            let title = property(self.link, child, "Name").await.unwrap_or_default();
            let window = theirs.iter().find(|window| window.title == title);
            let window = window.or_else(|| theirs.first()).copied();
            all.extend(self.below(child, window, DEEPEST).await);
        }
        said.insert("children".to_owned(), all.into());
        Some(said.into())
    }

    fn below<'a>(
        &'a mut self,
        at: &'a At,
        window: Option<&'a Window>,
        deep: usize,
    ) -> Pin<Box<dyn Future<Output = Option<Value>> + 'a>> {
        Box::pin(async move {
            let (mut said, children) = self.one(at, window).await?;
            let mut all = Vec::new();
            for child in &children {
                if deep == 0 || self.left == 0 || self.ends <= Instant::now() {
                    // Whoever reads it knows that this is not all.
                    said.insert("more".to_owned(), true.into());
                    break;
                }
                all.extend(self.below(child, window, deep - 1).await);
            }
            if !all.is_empty() {
                said.insert("children".to_owned(), all.into());
            }
            Some(said.into())
        })
    }

    /// What this one says of itself. Nothing when it is gone.
    async fn one(
        &mut self,
        at: &At,
        window: Option<&Window>,
    ) -> Option<(Map<String, Value>, Vec<At>)> {
        let link = self.link;
        self.left = self.left.saturating_sub(1);
        let (role, name, about, can, children) = tokio::join!(
            call::<_, String>(link, at, ACCESSIBLE, "GetRoleName", &()),
            property(link, at, "Name"),
            property(link, at, "Description"),
            call::<_, Vec<String>>(link, at, ACCESSIBLE, "GetInterfaces", &()),
            call::<_, Vec<At>>(link, at, ACCESSIBLE, "GetChildren", &()),
        );
        let can = can.unwrap_or_default();
        let can = |what: &str| can.iter().any(|can| can == what);
        let mut said = Map::new();
        said.insert("id".to_owned(), format!("{}{}", at.0, at.1).into());
        said.insert("role".to_owned(), role.ok()?.into());
        let texts = [
            ("title", name),
            ("description", about),
            ("value", value(link, at, can).await),
        ];
        for (what, text) in texts {
            if let Some(text) = text.filter(|text| !text.is_empty()) {
                said.insert(what.to_owned(), text.into());
            }
        }
        if window.is_some() && can(COMPONENT) {
            let frame = call(link, at, COMPONENT, "GetExtents", &(IN_WINDOW,)).await;
            if let Ok(frame) = frame {
                let frame = in_picture(frame, window, self.dense);
                said.insert("frame".to_owned(), frame.to_vec().into());
            }
        }
        let mut children = children.unwrap_or_default();
        children.retain(|(_, child)| child.as_str() != NULL);
        for (theirs, _) in &mut children {
            if theirs.is_empty() {
                theirs.clone_from(&at.0);
            }
        }
        Some((said, children))
    }
}

/// What is set or written in it.
async fn value(link: &Connection, at: &At, can: impl Fn(&str) -> bool) -> Option<String> {
    let number = "org.a11y.atspi.Value";
    if can(number) {
        let value: OwnedVariant = call(link, at, PROPERTIES, "Get", &(number, "CurrentValue"))
            .await
            .ok()?;
        return f64::try_from(value).ok().map(|value| value.to_string());
    }
    if can("org.a11y.atspi.EditableText") {
        let text = call(link, at, "org.a11y.atspi.Text", "GetText", &(0_i32, -1_i32));
        return text.await.ok();
    }
    None
}

/// The windows of the program that has this.
async fn theirs<'a>(link: &Connection, at: &At, windows: &'a [Window]) -> Vec<&'a Window> {
    let bus = "org.freedesktop.DBus";
    let who = "GetConnectionUnixProcessID";
    let of = (&*at.0,);
    let said = link.call_method(Some(bus), "/org/freedesktop/DBus", Some(bus), who, &of);
    let said = said.await.ok();
    let pid = said.and_then(|said| said.body().deserialize::<u32>().ok());
    let is_theirs = |window: &&Window| Some(window.pid) == pid.map(i64::from);
    windows.iter().filter(is_theirs).collect()
}

/// Where in the picture this place of a window is.
fn in_picture((x, y, width, height): Frame, window: Option<&Window>, dense: Dense) -> [i64; 4] {
    let (left, top) = window.map_or((0, 0), |window| window.at);
    let all = [
        i64::from(x) + left,
        i64::from(y) + top,
        i64::from(width),
        i64::from(height),
    ];
    all.map(|points| points * i64::from(dense.scale) / (100 * i64::from(dense.every)))
}

/// The one that an `id` names.
fn named(id: &str) -> Result<At> {
    let split = id.find('/').unwrap_or(id.len());
    let (who, which) = id.split_at(split);
    Ok((who.to_owned(), path(which)?))
}

fn path(which: &str) -> Result<OwnedObjectPath> {
    let path = zbus::ObjectPath::try_from(which);
    let path = path.map_err(|_| zbus::Error::Failure(format!("nothing there is called {which:?}")));
    path.map(|path| path.to_owned().into())
}

async fn call<B, R>(link: &Connection, at: &At, of: &str, method: &str, body: &B) -> Result<R>
where
    B: Serialize + DynamicType + Sync,
    R: for<'d> DynamicDeserialize<'d>,
{
    let said = link.call_method(Some(&*at.0), at.1.as_str(), Some(of), method, body);
    said.await?.body().deserialize()
}

async fn property(link: &Connection, at: &At, name: &str) -> Option<String> {
    let which = (ACCESSIBLE, name);
    let value = call(link, at, PROPERTIES, "Get", &which);
    let value: OwnedVariant = value.await.ok()?;
    String::try_from(value).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_names_the_same_one_again_and_nothing_else_does() {
        let id = ":1.4/org/a11y/atspi/accessible/7";
        let (who, which) = named(id).unwrap_or_else(|why| panic!("{why}"));
        assert_eq!(format!("{who}{which}"), id);
        for not in ["", "screen", ":1.4", ":1.4/a b"] {
            assert!(named(not).is_err(), "{not:?}");
        }
    }

    #[test]
    fn a_frame_is_in_pixels_of_the_picture() {
        let window = Window {
            id: 1,
            pid: 2,
            title: String::new(),
            at: (100, 50),
            is_focused: true,
        };
        let of = |scale, every| {
            let dense = Dense { scale, every };
            in_picture((10, 5, 20, 8), Some(&window), dense)
        };
        assert_eq!(of(200, 1), [220, 110, 40, 16]);
        assert_eq!(of(100, 2), [55, 27, 10, 4]);
    }
}
