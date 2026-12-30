use std::fmt;

use phux_protocol::v2::talk::{Chunk, Role};

use super::*;
use crate::Tested;

fn entry(id: impl fmt::Display, text: &str, queued: bool) -> Entry {
    Entry {
        id: format!("e{id}"),
        role: Role::User,
        text: text.to_owned(),
        truncated: false,
        is_final: true,
        queued,
        tool: None,
    }
}

fn ids(cut: &Cut) -> Vec<&str> {
    cut.entries.iter().map(|entry| entry.id.as_str()).collect()
}

/// Take all news, and check what each chunk weighs.
fn tell(picture: &mut Picture, known: &mut Cut) -> Tested {
    while picture.has_news() {
        let changes = picture.changes();
        assert!(!changes.is_empty());
        let chunk = Chunk { changes };
        assert!(serde_json::to_vec(&chunk)?.len() <= MAX_CHUNK_BYTES);
        for change in chunk.changes {
            known.take(change);
        }
    }
    Ok(())
}

/// However it changes and whenever somebody asks, they get to the same picture,
/// and it is the one that the same changes make without this in between.
#[test]
fn whoever_takes_the_changes_has_the_picture() -> Tested {
    let mut number: u64 = 7;
    let mut any = |most: u64| {
        number = number
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        (number >> 33) % most
    };
    for _ in 0..200 {
        let mut picture = Picture::default();
        let mut known = picture.cut();
        let mut plain = Cut::default();
        for step in 0..60 {
            let id = any(12);
            let change = match any(8) {
                0..=2 => {
                    // What waited is taken, and never the other way.
                    let name = format!("e{id}");
                    let had = plain.entries.iter().find(|entry| entry.id == name);
                    let queued = had.is_none_or(|had| had.queued) && any(2) == 0;
                    Change::Put(entry(id, &format!("text {step}\n"), queued))
                }
                3..=5 => Change::Add(Add {
                    id: format!("e{id}"),
                    text: format!(" \"{step}é"),
                }),
                6 => Change::Drop(format!("e{id}")),
                _ => Change::State(State {
                    title: Some(step.to_string()),
                    ..State::default()
                }),
            };
            match change.clone() {
                Change::Put(entry) => picture.put(entry),
                Change::Add(add) => picture.add(&add.id, &add.text),
                Change::Drop(id) => picture.drop(&id),
                Change::State(state) => picture.set_state(state),
                Change::Older(_) => {}
            }
            plain.take(change);
            if any(5) == 0 {
                tell(&mut picture, &mut known)?;
                assert_eq!(known, plain);
            }
        }
        for held in &picture.held {
            assert_eq!(held.bytes, size(&held.entry));
        }
        assert_eq!(picture.cut(), plain);
    }
    Ok(())
}

#[test]
fn the_oldest_go_first() -> Tested {
    let mut picture = Picture::default();
    picture.put(entry(0, "waits", true));
    for id in 1..=MAX_ENTRIES {
        picture.put(entry(id, "", false));
    }
    let mut known = picture.cut();
    assert_eq!(known.entries.len(), MAX_ENTRIES);
    assert!(known.older);
    assert_eq!(ids(&known).first(), Some(&"e2"));
    assert_eq!(ids(&known).last(), Some(&"e0"));
    picture.put(entry(500, "", false));
    tell(&mut picture, &mut known)?;
    assert_eq!(known, picture.cut());
    Ok(())
}

/// Even when each character takes two in JSON.
#[test]
fn a_cut_and_each_chunk_keep_their_weight() -> Tested {
    let text = "\n".repeat(MAX_TEXT_BYTES);
    let mut picture = Picture::default();
    let mut known = picture.cut();
    for id in 0..10 {
        picture.put(entry(id, &text, false));
    }
    tell(&mut picture, &mut known)?;
    let cut = picture.cut();
    assert!(serde_json::to_vec(&cut)?.len() <= MAX_CUT_BYTES);
    assert_eq!(ids(&cut), ["e7", "e8", "e9"]);
    assert_eq!(cut, known);
    Ok(())
}

#[test]
fn a_text_ends_where_its_limit_is() -> Tested {
    let mut picture = Picture::default();
    picture.put(entry(1, &"x".repeat(MAX_TEXT_BYTES - 1), false));
    let mut known = picture.cut();
    picture.add("e1", "éa");
    picture.add("e1", "b");
    tell(&mut picture, &mut known)?;
    let had = picture.get("e1").ok_or("nothing")?;
    assert!(had.truncated);
    assert_eq!(had.text.len(), MAX_TEXT_BYTES - 1);
    assert_eq!(known, picture.cut());
    Ok(())
}

#[test]
fn the_newest_follow_what_is_there() {
    let newest = |ids: &[u64]| {
        ids.iter()
            .map(|id| entry(*id, "", false))
            .collect::<Vec<_>>()
    };
    let new = |older| {
        let mut picture = Picture::default();
        picture.begin(newest(&[3, 4]), older);
        picture.put(entry(9, "", true));
        picture
    };
    let mut picture = new(false);
    assert!(picture.newest(newest(&[4, 9, 5])));
    assert_eq!(ids(&picture.cut()), ["e3", "e4", "e9", "e5"]);
    // One in between, one before the first, and none that is known.
    assert!(!new(false).newest(newest(&[3, 7, 4])));
    assert!(!new(false).newest(newest(&[2, 3, 4])));
    assert!(!new(false).newest(newest(&[7])));
    // The limits left out what was before.
    let mut picture = new(true);
    assert!(picture.newest(newest(&[2, 3, 4, 5])));
    assert_eq!(ids(&picture.cut()), ["e3", "e4", "e5", "e9"]);
    let mut picture = Picture::default();
    assert!(picture.newest(newest(&[1, 2])));
}

#[test]
fn nothing_new_is_no_news() {
    let mut picture = Picture::default();
    picture.put(entry(1, "a", false));
    picture.cut();
    picture.put(entry(1, "a", false));
    picture.add("e2", "nobody has it");
    picture.drop("e2");
    assert!(!picture.has_news());
    assert!(picture.changes().is_empty());
}
