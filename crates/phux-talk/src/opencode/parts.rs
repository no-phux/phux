//! What the stream says of messages while they are written.

use std::collections::HashMap;

use phux_protocol::v2::talk::{Role, ToolStatus};

use super::event::What;
use super::message::{is_blank, retrying, said, tool};
use crate::picture::Picture;
use crate::words::{Cleaner, overlap};

/// The texts and thoughts that are written now.
#[derive(Debug, Default)]
pub(super) struct Parts(HashMap<String, Part>);

/// One of them.
#[derive(Debug)]
struct Part {
    cleaner: Cleaner,
    at: At,
}

#[derive(Debug)]
enum At {
    /// Nothing of it is shown, as this was blank so far.
    New(Role, String),
    /// What comes goes to its end.
    Follows,
    /// It was read while it was written. Nobody says how much of what comes was
    /// in it by then, so these pieces wait until one does not fit.
    Joins(Vec<String>),
}

impl Parts {
    pub(super) fn hear(&mut self, picture: &mut Picture, what: What) {
        match what {
            What::Waits { id, item } => {
                if picture.get(&id).is_none()
                    && let Some(entry) = item.entry(&id)
                {
                    picture.put(entry);
                }
            }
            What::Cancelled(id) => {
                if picture.get(&id).is_some_and(|entry| entry.queued) {
                    picture.drop(&id);
                }
            }
            What::Began { id, role } => self.began(picture, id, role),
            What::More { id, text } => self.more(picture, &id, &text),
            What::Ended { id, role, text } => self.ended(picture, &id, role, &text),
            What::Retries { message, error } => picture.put(retrying(&message, &error)),
            What::Past(id) => picture.drop(&id),
            what => use_of_tool(picture, what),
        }
    }

    fn began(&mut self, picture: &Picture, id: String, role: Role) {
        // One that was read stays. One that began here begins again when the
        // step is tried again.
        if picture.get(&id).is_none() || self.0.contains_key(&id) {
            let cleaner = Cleaner::default();
            let at = At::New(role, String::new());
            self.0.insert(id, Part { cleaner, at });
        }
    }

    fn more(&mut self, picture: &mut Picture, id: &str, text: &str) {
        let read = picture.get(id);
        let is_new = matches!(self.0.get(id), Some(part) if matches!(part.at, At::New(..)));
        if !is_new && read.is_none_or(|entry| entry.is_final) {
            // It was read when it was over, or left out for the limits.
            return;
        }
        let had = read.map_or_default(|entry| entry.text.as_str());
        let part = self.0.entry(id.to_owned()).or_insert_with(|| Part {
            cleaner: Cleaner::default(),
            at: At::Joins(Vec::new()),
        });
        let text = part.cleaner.push(text);
        let text = match &mut part.at {
            At::New(role, before) => {
                before.push_str(&text);
                let entry = said(id, *role, before, false);
                if !is_blank(&entry) {
                    picture.put(entry);
                    part.at = At::Follows;
                }
                return;
            }
            At::Follows => text,
            At::Joins(pieces) => {
                pieces.push(text);
                if had.contains(&pieces.concat()) {
                    return;
                }
                let known = overlap(had, pieces);
                let new = pieces.split_off(known).concat();
                part.at = At::Follows;
                new
            }
        };
        picture.add(id, &text);
    }

    fn ended(&mut self, picture: &mut Picture, id: &str, role: Role, text: &str) {
        let began = self.0.remove(id).is_some();
        if !began && picture.get(id).is_none() {
            // It was left out for the limits.
            return;
        }
        let entry = said(id, role, text, true);
        if is_blank(&entry) {
            picture.drop(id);
        } else {
            picture.put(entry);
        }
    }
}

fn use_of_tool(picture: &mut Picture, what: What) {
    let (id, name, summary, status, output) = match what {
        What::Tool { id, name } if picture.get(&id).is_none() => {
            (id, name, String::new(), ToolStatus::Running, String::new())
        }
        What::Called { id, summary } => {
            let Some((name, _)) = running(picture, &id) else {
                return;
            };
            (id, name, summary, ToolStatus::Running, String::new())
        }
        What::Gave { id, status, output } => {
            let Some((name, summary)) = running(picture, &id) else {
                return;
            };
            (id, name, summary, status, output)
        }
        _ => return,
    };
    picture.put(tool(&id, &name, summary, status, &output));
}

/// The name and the summary of a tool that is not over.
fn running(picture: &Picture, id: &str) -> Option<(String, String)> {
    let entry = picture.get(id).filter(|entry| !entry.is_final)?;
    let tool = entry.tool.as_ref()?;
    Some((tool.name.clone(), tool.summary.clone()))
}

#[cfg(test)]
#[path = "parts_tests.rs"]
mod tests;
