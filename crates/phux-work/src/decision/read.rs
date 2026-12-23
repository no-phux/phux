//! Snapshot pagination and resumable changes share the same commit sequence.

use rusqlite::{Connection, params};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Decision, Error, Payload, Provenance, State, invalid, snapshot};

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Filter {
    state: Option<State>,
    source: Option<String>,
    cursor: Option<String>,
    limit: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Changes {
    #[serde(default)]
    after: i64,
    limit: Option<u32>,
}

fn watermark(conn: &Connection) -> Result<i64, Error> {
    Ok(
        conn.query_row("SELECT coalesce(max(seq),0) FROM decision_event", [], |r| {
            r.get(0)
        })?,
    )
}

fn offset(cursor: Option<&str>, scope: &str) -> Result<u32, Error> {
    let Some(cursor) = cursor else { return Ok(0) };
    let (version, index) = cursor
        .rsplit_once(':')
        .ok_or_else(|| invalid("bad cursor"))?;
    if version != scope {
        return Err(invalid("stale cursor; restart list"));
    }
    index.parse().map_err(|_| invalid("bad cursor"))
}

// Native mail is a recipient-scoped observation. No delivery state is copied
// into the decision journal, and simply listing never takes or reads mail.
const ROWS: &str = "
WITH latest AS (
 SELECT id,max(revision) AS revision FROM decision_event WHERE item!='null' GROUP BY id
), inbox AS (
 SELECT e.id,e.item,json_extract(e.item,'$.urgency') AS urgency,
 json_extract(e.item,'$.created_at_ms') AS created,json_extract(e.item,'$.state') AS state,
 e.source,NULL AS thread,NULL AS body,first.actor=?1 AS own
 FROM latest JOIN decision_event e USING(id,revision)
 JOIN decision_event first ON first.id=e.id AND first.revision=1
 UNION ALL
 SELECT 'mail:'||lower(hex(m.id))||':'||d.recipient_key,NULL,0,
 unixepoch(m.created_at)*1000,'needs_you','mail',m.thread,substr(m.body,1,2048),0
 FROM mail_delivery d JOIN decision_ask m ON m.id=d.mail_id
 WHERE d.recipient_key=?1
)
SELECT id,item,created,thread,body,own FROM inbox
 WHERE (?2 IS NULL OR state=?2) AND (?3 IS NULL OR source=?3) AND (?4 IS NULL OR id=?4)
 ORDER BY urgency DESC,created,id LIMIT ?5 OFFSET ?6";

fn row_item(row: &rusqlite::Row<'_>) -> Result<Decision, Error> {
    if let Some(item) = row.get::<_, Option<String>>(1)? {
        let mut decision = serde_json::from_str(&item)?;
        if row.get::<_, bool>(5)? {
            super::hide_approval(&mut decision);
        }
        return Ok(decision);
    }
    let created =
        u64::try_from(row.get::<_, i64>(2)?).map_err(|_| invalid("invalid mail timestamp"))?;
    Ok(Decision {
        id: row.get(0)?,
        source: "mail".into(),
        source_revision: 1,
        revision: 1,
        state: State::NeedsYou,
        title: row.get(3)?,
        payload: Payload::FreeText {
            prompt: row.get(4)?,
        },
        artifacts: vec![],
        urgency: 0,
        provenance: Provenance {
            host: "local".into(),
            ..Default::default()
        },
        actions: vec![],
        created_at_ms: created,
        updated_at_ms: created,
        value: None,
    })
}

pub(super) fn get(conn: &Connection, actor: &str, params: &Value) -> Result<Decision, Error> {
    let id = params["id"]
        .as_str()
        .ok_or_else(|| invalid("id required"))?;
    if !id.starts_with("mail:") {
        return snapshot(conn, id, None);
    }
    let mut statement = conn.prepare(ROWS)?;
    let mut rows = statement.query(params![
        actor,
        rusqlite::types::Null,
        rusqlite::types::Null,
        id,
        1,
        0
    ])?;
    row_item(rows.next()?.ok_or_else(|| invalid("unknown mail"))?)
}

pub(super) fn list(conn: &Connection, actor: &str, params: Value) -> Result<Value, Error> {
    let filter: Filter = serde_json::from_value(params)?;
    let seq = watermark(conn)?;
    // Mail delivered by a disabled keeper cannot advance this journal.
    let instance: String =
        conn.query_row("SELECT nonce FROM decision_instance", [], |r| r.get(0))?;
    let scope = serde_json::to_string(&(instance, seq, actor, filter.state, &filter.source))?;
    let start = offset(filter.cursor.as_deref(), &scope)?;
    let limit = filter.limit.unwrap_or(100).clamp(1, 500);
    let state = serde_json::to_value(filter.state)?;
    let mut statement = conn.prepare(ROWS)?;
    let rows = statement.query(params![
        actor,
        state.as_str(),
        filter.source,
        Option::<String>::None,
        limit + 1,
        start
    ])?;
    let (items, more) = page(rows, limit, row_item)?;
    let next = more.then(|| format!("{scope}:{}", u64::from(start) + items.len() as u64));
    Ok(json!({"schema_version":1,"items":items,"cursor":seq,"next_cursor":next}))
}

pub(super) fn events(conn: &Connection, actor: &str, params: Value) -> Result<Value, Error> {
    let changes: Changes = serde_json::from_value(params)?;
    let seq = watermark(conn)?;
    if !(0..=seq).contains(&changes.after) {
        return Err(invalid("cursor ahead of journal; relist"));
    }
    let limit = changes.limit.unwrap_or(100).clamp(1, 500);
    let mut statement = conn.prepare(
        "SELECT seq,id,revision,actor,action,item FROM decision_event
        WHERE seq>? AND (item!='null' OR actor=?) ORDER BY seq LIMIT ?",
    )?;
    let rows = statement.query(params![changes.after, actor, limit + 1])?;
    let (events, more) = page(rows, limit, event)?;
    let next = if more {
        events
            .last()
            .and_then(|e| e["seq"].as_i64())
            .ok_or_else(|| invalid("missing event sequence"))?
    } else {
        seq
    };
    Ok(json!({"schema_version":1,"events":events,"cursor":seq,"next_after":next}))
}

fn event(row: &rusqlite::Row<'_>) -> Result<Value, Error> {
    let item: Value = serde_json::from_str(&row.get::<_, String>(5)?)?;
    Ok(json!({
        "seq": row.get::<_,i64>(0)?,
        "id": row.get::<_,String>(1)?,
        "revision": row.get::<_,i64>(2)?,
        "actor": row.get::<_,String>(3)?,
        "action": row.get::<_,String>(4)?,
        "item": item
    }))
}

/// Reserve space for the envelope and escaped cursor under the keeper line cap.
fn page<T: serde::Serialize>(
    mut rows: rusqlite::Rows<'_>,
    limit: u32,
    decode: impl Fn(&rusqlite::Row<'_>) -> Result<T, Error>,
) -> Result<(Vec<T>, bool), Error> {
    let mut items = Vec::new();
    let mut bytes = 0;
    while let Some(row) = rows.next()? {
        let item = decode(row)?;
        bytes += serde_json::to_vec(&item)?.len();
        if items.len() == limit as usize || bytes > 900_000 {
            return Ok((items, true));
        }
        items.push(item);
    }
    Ok((items, false))
}
