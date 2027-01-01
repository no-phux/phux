//! Rows that nobody writes every day, and that either store must read alike.

use super::damage::{none, same_of};
use super::{NOW, blood_ok, dump, full};
use crate::support::{raw, reseal};
use phux_server::org_store::v2::Store;
use serde_json::json;

fn nested(levels: usize) -> String {
    format!("{}{}", "[".repeat(levels), "]".repeat(levels))
}

fn values() -> Vec<String> {
    let mut values: Vec<String> = [
        "0",
        "-0",
        "-1",
        "1.0",
        "1e2",
        "0.1",
        "1e400",
        "-1e400",
        "1e-400",
        "5e-324",
        "9223372036854775807",
        "9223372036854775808",
        "18446744073709551615",
        "18446744073709551616",
        "123456789012345678901234567890",
        "01",
        "1.",
        ".5",
        "+1",
        "NaN",
        "null",
        "true",
        "\"\"",
        "\"\\u0000\"",
        "\"\\ud800\"",
        "\"\\udc00\"",
        "\"\\ud83d\\ude00\"",
        "\"\u{0}\"",
        "\"\t\"",
        "\"\u{7f}\"",
        "\"\u{85}\"",
        "\"\u{a0}\"",
        "\"\u{200b}\"",
        "\"\u{2028}\"",
        "\"\u{3000}\"",
        "\"\u{feff}\"",
        "\"a\\/b\"",
        "\"\\x\"",
        "{}",
        "[]",
        "{\"a\":1,\"a\":2}",
        "{\"a\":1,\"\\u0061\":2}",
        "{\"\":1}",
        "[1,]",
        "{\"here\":null}",
        "\"here\"",
        "{\"here\":1}",
        " 7 ",
        "7 8",
    ]
    .iter()
    .map(ToString::to_string)
    .collect();
    for levels in [250, 253, 254, 255, 256, 257] {
        values.push(nested(levels));
    }
    values.push(format!("\"{}\"", "a".repeat(256)));
    values.push(format!("\"{}\"", "a".repeat(257)));
    values.push(format!("\"{}\"", "a".repeat(100_000)));
    values
}

/// What a field of a record could hold, each put in every kind of record as a
/// field that nobody knows, and in place of a number and of a name.
#[test]
#[ignore = "needs blood/store"]
fn both_read_odd_values_alike() {
    let (_dir, path, _) = full();
    let values = values();
    let fields = {
        let db = raw(&path);
        let mut fields: Vec<(&str, &str, String)> = Vec::new();
        for (table, column) in [
            ("sessions", "record"),
            ("tabs", "record"),
            ("blocks", "record"),
            ("closes", "record"),
            ("owed", "record"),
            ("stops", "record"),
            ("externals", "record"),
            ("receipts", "receipt"),
            ("runs", "record"),
        ] {
            fields.push((table, column, "later".to_owned()));
            let sql = format!(
                "SELECT DISTINCT fullkey FROM (SELECT {column} AS r FROM {table} LIMIT 6),
                 json_tree(r) WHERE fullkey <> '$' AND fullkey NOT LIKE '%[%'"
            );
            let mut all = db.prepare(&sql).unwrap();
            let all = all.query_map([], |row| row.get::<_, String>(0)).unwrap();
            fields.extend(all.map(|at| (table, column, at.unwrap())));
        }
        fields
    };
    let (mut odd, mut tried) = (Vec::new(), 0);
    for (table, column, field) in &fields {
        for value in &values {
            // Nobody writes these. serde takes a list for a record whose every
            // field has a default, and no `-0` for a whole number.
            let is_known = match value.as_str() {
                "[]" => ["$.attrs", "$.chosen"].contains(&field.as_str()),
                "-0" => field.ends_with("pid") || field.ends_with("pgid"),
                _ => false,
            };
            if is_known {
                continue;
            }
            let what = format!(
                "{table} {field} = {}",
                &value[..value.floor_char_boundary(40)]
            );
            odd.extend(same_of(&path, &what, |path| {
                let db = raw(path);
                let text = if field == "later" {
                    format!("'{{\"later\":' || ?1 || ',' || substr({column}, 2)")
                } else {
                    // `json_set` would make the value its own.
                    format!("replace(json_set({column}, '{field}', 'HERE'), '\"HERE\"', ?1)")
                };
                let sql = format!("UPDATE {table} SET {column} = {text} WHERE rowid = (SELECT MIN(rowid) FROM {table})");
                db.execute(&sql, [value]).unwrap();
                reseal(&db, table);
            }));
            tried += 1;
        }
    }
    println!("{tried} odd values in {} fields", fields.len());
    none(&odd, tried);
}

/// Stacks and splits that no build makes.
#[test]
#[ignore = "needs blood/store"]
fn both_mend_the_same_odd_layouts() {
    let (_dir, path, _) = full();
    let of = |sql: &str| -> Vec<String> {
        let db = raw(&path);
        let mut all = db.prepare(sql).unwrap();
        let all = all.query_map([], |row| row.get(0)).unwrap();
        all.map(Result::unwrap).collect()
    };
    let keys = of("SELECT json_extract(record, '$.key') FROM blocks");
    let layouts = of("SELECT json_extract(record, '$.layout') FROM tabs");
    let leaf = |keys: &[&String], front: u32| json!({"leaf": {"blocks": keys, "front": front}});
    let mut tries = Vec::new();
    for a in &keys {
        tries.push(leaf(&[a, a], 1));
        for b in keys.iter().filter(|b| *b != a) {
            tries.push(leaf(&[a, b, a], 2));
            for share in [0, 1, 9_999, 10_000] {
                let split = json!({"split": {"axis": "row", "share": share,
                    "first": leaf(&[a, b], 1), "second": leaf(&[b, a, b], 0)}});
                tries.push(split);
            }
        }
    }
    let mut odd = Vec::new();
    for row in 0..layouts.len() {
        for layout in &tries {
            odd.extend(same_of(&path, &format!("tab {row} {layout}"), |path| {
                let db = raw(path);
                let sql = format!(
                    "UPDATE tabs SET record = json_set(record, '$.layout', json(?1))
                     WHERE rowid = (SELECT rowid FROM tabs LIMIT 1 OFFSET {row})"
                );
                db.execute(&sql, [layout.to_string()]).unwrap();
                reseal(&db, "tabs");
            }));
        }
    }
    none(&odd, tries.len() * layouts.len());
}

/// Cells that a newer build might write in columns of its own.
#[test]
#[ignore = "needs blood/store"]
fn columns_of_a_newer_build_keep_any_value() {
    let (_dir, path, model) = full();
    let db = raw(&path);
    for (table, at) in [
        ("sessions", "key"),
        ("meta", "k"),
        ("blocks", "key"),
        ("data", "key"),
    ] {
        db.execute_batch(&format!(
            "ALTER TABLE {table} ADD COLUMN \"la\"\"ter\"; ALTER TABLE {table} ADD COLUMN \"é select\";
             UPDATE {table} SET \"la\"\"ter\" = CASE rowid % 6 WHEN 0 THEN -7 WHEN 1 THEN -0.5 WHEN 2 THEN 'a' || char(0) || 'b'
               WHEN 3 THEN '' WHEN 4 THEN -9223372036854775807 - 1 ELSE x'' END, \"é select\" = 1e300 WHERE {at} IS NOT NULL"
        ))
        .unwrap();
        reseal(&db, table);
    }
    drop(db);
    let before = dump(&path);
    blood_ok(&["again", path.to_str().unwrap()]);
    assert_eq!(dump(&path), before);
    let opened = Store::open(&path, NOW).unwrap();
    assert!(!opened.mended, "{:?}", opened.unseen);
    assert_eq!(opened.model, model);
}
