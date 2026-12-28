//! What a client shows of a chat: Markdown that reads well as plain text too.
//!
//! Every line that somebody wrote is a quote, so none can pass for a heading or
//! for another one's name.

use std::fmt::Write as _;

use jiff::civil::Date;
use jiff::tz::TimeZone;

use crate::log::Log;
use crate::{Line, What};

/// Most bytes of it.
const MOST_BYTES: usize = 1024 * 1024;

pub(crate) fn page(log: &Log, at: &str, zone: &TimeZone) -> String {
    let mut size = 0;
    let shown = log.newest().rev().map(|line| (line, block(line, at, zone)));
    let mut shown: Vec<_> = shown
        .take_while(|(_, text)| {
            size += text.len();
            size <= MOST_BYTES
        })
        .collect();
    shown.reverse();
    if shown.is_empty() {
        return format!(
            "Nobody has said anything yet. `phux chat invite {at}` lets somebody in.\n"
        );
    }
    let mut page = String::new();
    let mut day = None;
    for (line, text) in shown {
        let date = line.at.to_zoned(zone.clone()).date();
        if day != Some(date) {
            page.push_str(&heading(date));
            day = Some(date);
        }
        page.push_str(&text);
    }
    page
}

/// The least heading, which clients draw quieter than what people say.
fn heading(date: Date) -> String {
    format!("###### {}\n\n", date.strftime("%A, %-d %B %Y"))
}

fn block(line: &Line, chat: &str, zone: &TimeZone) -> String {
    let time = line.at.to_zoned(zone.clone()).strftime("%H:%M").to_string();
    let by = &line.by;
    let text = match &line.what {
        What::Said(text) => text,
        What::Added(member) => return format!("{time} {by} added {}\n\n", member.at),
        What::Removed(member) => {
            let how = line.undone_by(chat);
            let how = how.map_or_default(|how| format!(". {how}"));
            return format!("{time} {by} took {} out{how}\n\n", member.at);
        }
    };
    let mut block = format!("**{by}** {time}\n\n");
    let mut lines = text.trim_end().lines().peekable();
    while let Some(line) = lines.next() {
        // Two spaces keep a line of its own where Markdown would join them.
        let ends = if lines.peek().is_some() { "  " } else { "" };
        let _ = writeln!(block, "> {line}{ends}");
    }
    block.push('\n');
    block
}
