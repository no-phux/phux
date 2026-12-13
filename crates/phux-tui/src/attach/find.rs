//! Find in all panes: the search runs as a job over
//! [`phux_client::search`], its hits open as a picker, and choosing one
//! arms a [`Pending`] landing. The driver settles the landing once the pane
//! has focus and enough of its history has loaded: copy mode opens on the
//! hit, with the search kept for `n`/`N`.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use phux_client::search::Hit;
use phux_protocol::ResourceId;

use crate::attach::Dial;
use crate::attach::connection::Connection;
use crate::attach::jobs::{JobDone, Picker, Toast};
use crate::render::overlay::SelectItem;

/// Lines the results picker lists.
const RESULTS: usize = 50;

/// How long a landing waits for its pane to take focus and load the hit.
const LANDING_WAIT: Duration = Duration::from_secs(10);

/// A chosen hit, waiting for its pane to be focused and loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::attach) struct Pending {
    /// The pane the hit is in.
    pub(in crate::attach) pane: ResourceId,
    /// The text searched for.
    pub(in crate::attach) needle: String,
    /// Which match, counting from the newest.
    pub(in crate::attach) nth: usize,
    /// Give up waiting after this; land on what has loaded.
    pub(in crate::attach) until: Instant,
}

// ponytail: one process-wide slot, because a landing outlives the session
// switch that reaches its pane; per-loop state if two attaches ever share a
// process.
static PENDING: Mutex<Option<Pending>> = Mutex::new(None);

/// Land on `nth` match of `needle` in `pane` once it has focus.
pub(in crate::attach) fn arm(pane: ResourceId, needle: String, nth: usize) {
    *PENDING.lock().unwrap_or_else(PoisonError::into_inner) = Some(Pending {
        pane,
        needle,
        nth,
        until: Instant::now() + LANDING_WAIT,
    });
}

/// The landing for `focused`, if one waits for it. A landing past its wait
/// for a pane that never took focus is dropped.
pub(in crate::attach) fn pending_for(focused: Option<&ResourceId>) -> Option<Pending> {
    let mut slot = PENDING.lock().unwrap_or_else(PoisonError::into_inner);
    let pending = slot.as_ref()?;
    if Some(&pending.pane) == focused {
        return Some(pending.clone());
    }
    if Instant::now() > pending.until {
        *slot = None;
    }
    None
}

/// The landing is done.
pub(in crate::attach) fn clear() {
    *PENDING.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// The job behind `find-in-panes { text }`: search every pane over its own
/// connection to `dial`, then list the hits.
pub(in crate::attach) async fn run(dial: Dial, needle: String) -> JobDone {
    let found = async {
        let mut conn = Connection::connect_dial(&dial).await?;
        phux_client::search::search(&mut conn, &needle, RESULTS).await
    }
    .await;
    match found {
        Ok(hits) if hits.is_empty() => JobDone::toast(Toast::new(
            "Find in all panes",
            format!("No pane shows \"{needle}\"."),
        )),
        Ok(hits) => JobDone::picker(Picker {
            title: format!("\"{needle}\" in all panes"),
            items: hits.iter().map(|hit| item(hit, &needle)).collect(),
        }),
        Err(err) => JobDone::toast(Toast::new("Find in all panes failed", err.to_string())),
    }
}

/// A picker row: the line, with where it is beside it; choosing it lands
/// there.
fn item(hit: &Hit, needle: &str) -> SelectItem {
    let mut args = BTreeMap::from([
        ("resource".to_owned(), toml::Value::String(hit.pane.clone())),
        ("text".to_owned(), toml::Value::String(needle.to_owned())),
        ("nth".to_owned(), toml::Value::Integer(i64::from(hit.nth))),
    ]);
    if let Some(session) = &hit.session {
        args.insert("session".to_owned(), toml::Value::String(session.clone()));
    }
    let place = hit.session.as_deref().map_or_else(
        || format!("{} · {} up", hit.pane, hit.lines_up),
        |session| format!("{session} {} · {} up", hit.pane, hit.lines_up),
    );
    SelectItem::new(hit.text.clone(), crate::attach::resolved("find-jump", args)).secondary(place)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A landing waits for its own pane, and one that never got focus is
    /// dropped once its wait is over.
    #[test]
    fn a_landing_waits_for_its_pane_then_expires() {
        let pane = ResourceId::local(7);
        arm(pane.clone(), "boom".to_owned(), 2);
        assert_eq!(pending_for(Some(&ResourceId::local(1))), None);
        let pending = pending_for(Some(&pane));
        let armed = pending.as_ref().map(|p| (p.needle.as_str(), p.nth));
        assert_eq!(armed, Some(("boom", 2)));

        // Its wait runs out.
        arm(pane.clone(), "boom".to_owned(), 2);
        if let Some(pending) = PENDING
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
        {
            pending.until = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(2));
        assert_eq!(pending_for(None), None);
        assert_eq!(pending_for(Some(&pane)), None, "dropped, not kept");
    }

    #[test]
    fn a_row_jumps_to_its_pane_and_match() {
        let hit = Hit {
            pane: "@7".to_owned(),
            session: Some("work".to_owned()),
            lines_up: 5012,
            nth: 3,
            text: "error: boom".to_owned(),
        };
        let row = item(&hit, "boom");
        assert_eq!(row.secondary.as_deref(), Some("work @7 · 5012 up"));
        assert_eq!(row.action.action, "find-jump");
        assert_eq!(row.action.args["resource"].as_str(), Some("@7"));
        assert_eq!(row.action.args["nth"].as_integer(), Some(3));
        assert_eq!(row.action.args["session"].as_str(), Some("work"));
    }
}
