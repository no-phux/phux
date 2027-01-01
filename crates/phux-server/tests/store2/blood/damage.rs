//! Both stores open the same damaged files, and must do the same with them.

use std::collections::BTreeSet;
use std::path::Path;

use phux_server::org_store::v2::Store;

use super::{NOW, blood, dump, full};
use crate::server::busy_and;
use crate::support::{copy, end, raw, reseal};

/// Both open a copy of what `damage` left, and must leave the same. What they
/// did differently.
pub(super) fn same_of(path: &Path, what: &str, damage: impl Fn(&Path)) -> Option<String> {
    let (_a, ours) = copy(path);
    damage(&ours);
    let (_b, theirs) = copy(&ours);
    let opened = Store::open(&ours, NOW).map(|opened| opened.mended);
    let (ok, said) = blood(&["check", theirs.to_str().unwrap()]);
    let dir = |path: &Path| path.parent().unwrap().to_str().unwrap().to_owned();
    let (here, there) = (dir(&ours), dir(&theirs));
    let mended = match opened {
        Ok(mended) => mended,
        Err(error) => {
            let (error, said) = (
                error.to_string().replace(&here, ""),
                said.replace(&there, ""),
            );
            // Of a thing of the wrong kind either says it in its own way.
            let own = ["invalid utf-8", "Invalid column type", "its own value"];
            let same = said.trim_end() == error
                || (own.iter().any(|own| error.contains(own)) && said.contains("is damaged: "));
            return (ok || !same).then(|| format!("{what}: we say {error}, and it {said}"));
        }
    };
    if !ok || mended != said.contains(", mended") {
        return Some(format!(
            "{what}: we open it, mended {mended}, and it {said}"
        ));
    }
    let (left, right) = (dump(&ours), dump(&theirs));
    for (table, rows) in &left {
        // Where a damaged log was put has the folder in it.
        let plain = |rows: &[String], dir: &str| {
            let rows = rows.iter().map(|row| row.replace(dir, ""));
            rows.collect::<BTreeSet<_>>()
        };
        let (a, b) = (plain(rows, &here), plain(&right[table], &there));
        if a != b {
            let (ours, its): (Vec<_>, Vec<_>) =
                (a.difference(&b).collect(), b.difference(&a).collect());
            return Some(format!("{what}: {table}\n  ours {ours:#?}\n  its {its:#?}"));
        }
    }
    None
}

pub(super) fn none(differences: &[String], of: usize) {
    let all = differences.join("\n");
    assert!(
        differences.is_empty(),
        "{} of {of}:\n{all}",
        differences.len()
    );
}

/// Each column of each row, changed in several ways, with and without a
/// checksum that vouches for it.
#[test]
#[ignore = "needs blood/store"]
fn both_make_the_same_of_a_damaged_row() {
    let (_dir, path, _) = full();
    let db = raw(&path);
    let mut tried = 0;
    let mut odd = Vec::new();
    for table in dump(&path).keys().filter(|table| *table != "quarantine") {
        let list = format!("SELECT * FROM {table}");
        let names = db.prepare(&list).unwrap();
        let names: Vec<_> = names.column_names().map(str::to_owned).collect();
        let count: i64 = db
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap();
        for row in (0..count).step_by(usize::try_from(count / 4 + 1).unwrap()) {
            for name in &names {
                for (way, to) in [
                    ("empty", "x''".to_owned()),
                    ("a number", "7".to_owned()),
                    ("cut", format!("substr({name}, 1, length({name}) - 1)")),
                    ("quoted", format!("quote({name})")),
                ] {
                    for sealed in [false, true] {
                        let what = format!("{table} {row} {name} {way} {sealed}");
                        odd.extend(same_of(&path, &what, |path| {
                            let db = raw(path);
                            let sql = format!(
                                "UPDATE OR IGNORE {table} SET {name} = {to} WHERE rowid =
                                 (SELECT rowid FROM {table} LIMIT 1 OFFSET {row})"
                            );
                            db.execute(&sql, []).unwrap();
                            if sealed && name != "sum" {
                                reseal(&db, table);
                            }
                        }));
                        tried += 1;
                    }
                }
            }
        }
    }
    println!("{tried} damaged rows");
    none(&odd, tried);
}

/// Records that break a rule and whose checksums are right.
#[test]
#[ignore = "needs blood/store"]
fn both_mend_the_same_broken_rules() {
    let (_dir, path, _) = full();
    let edits = [
        ("sessions", "$.revision", "0"),
        ("sessions", "$.name", "' '"),
        ("sessions", "$.lifetime", "'ephemeral'"),
        ("sessions", "$.tabs", "json('[]')"),
        ("tabs", "$.revision", "0"),
        ("tabs", "$.name", "''"),
        ("blocks", "$.revision", "0"),
        ("blocks", "$.name", "''"),
        ("blocks", "$.borrowed", "json('true')"),
        ("blocks", "$.facts.placeable", "json('false')"),
        ("blocks", "$.facts.needs_binding", "json('true')"),
        ("blocks", "$.facts.can_be_bound_to", "json('false')"),
        ("blocks", "$.run.id", "0"),
        ("blocks", "$.run.ended", "5"),
        ("blocks", "$.external", "'another'"),
        ("blocks", "$.detached", "json('null')"),
        ("closes", "$.force", "7"),
        ("externals", "$.left", "7"),
        ("externals", "$.closed", "7"),
        ("stops", "$.run.state", "'ended'"),
    ];
    let mut odd = Vec::new();
    for (table, field, to) in edits {
        odd.extend(same_of(&path, &format!("{table} {field}"), |path| {
            let db = raw(path);
            db.execute_batch(&format!(
                "UPDATE {table} SET record = json_set(record, '{field}', {to});"
            ))
            .unwrap();
            // The columns beside the text say the same.
            match field {
                "$.revision" => db
                    .execute_batch(&format!("UPDATE {table} SET revision = {to}"))
                    .unwrap(),
                "$.closed" => db.execute_batch("UPDATE externals SET closed = 7").unwrap(),
                _ => {}
            }
            reseal(&db, table);
        }));
    }
    for table in ["sessions", "tabs", "blocks", "closes", "externals", "stops"] {
        for row in 0..9 {
            odd.extend(same_of(
                &path,
                &format!("{table} without row {row}"),
                |path| {
                    raw(path)
                        .execute_batch(&format!(
                            "DELETE FROM {table} WHERE rowid =
                         (SELECT rowid FROM {table} LIMIT 1 OFFSET {row})"
                        ))
                        .unwrap();
                },
            ));
        }
    }
    none(&odd, edits.len() + 54);
}

/// Bytes anywhere in the file and in its log.
#[test]
#[ignore = "needs blood/store"]
fn both_make_the_same_of_a_damaged_file() {
    let server = busy_and(false);
    let (_dir, running) = copy(&server.path());
    let (_other, stopped, _) = full();
    let flips = std::env::var("STORE2_FLIPS").ok();
    let flips: u64 = flips.map_or(300, |flips| flips.parse().unwrap());
    let mut at = 7_u64;
    let mut odd = Vec::new();
    for turn in 0..flips {
        at = at * 1_103_515_245 % 4_294_967_291;
        let (path, part) = match turn % 3 {
            0 => (&running, "-wal"),
            1 => (&running, ""),
            _ => (&stopped, ""),
        };
        odd.extend(same_of(
            path,
            &format!("byte {at} of {part:?} {turn}"),
            |path| {
                let file = end(path, part);
                let mut bytes = std::fs::read(&file).unwrap();
                let at = usize::try_from(at).unwrap() % bytes.len();
                bytes[at] ^= 1 << (turn % 8);
                std::fs::write(&file, bytes).unwrap();
            },
        ));
    }
    odd.extend(same_of(&running, "no log", |path| {
        std::fs::remove_file(end(path, "-wal")).unwrap();
    }));
    odd.extend(same_of(&running, "an empty log", |path| {
        std::fs::write(end(path, "-wal"), b"").unwrap();
    }));
    none(&odd, usize::try_from(flips).unwrap() + 2);
}
