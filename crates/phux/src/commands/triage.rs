//! The interactive `phux decision` adapter. The CLI and this window use
//! the same decision calls; native attach borrows the tty only on drill.
use phux_client::watch::{FleetSubscription, WatchItem, subscribe_fleet};
use phux_protocol::wire::frame::AgentEvent;
use phux_tui::attach::driver::{
    inbox::{Inbox, Intent, Window},
    native,
};
use phux_work::{
    Client,
    decision::{Act, Decision},
};
use serde_json::{Value, json};
use std::{path::Path, process::ExitCode, time::Duration};
use tokio::runtime::Runtime;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub(super) fn run(socket: Option<&Path>, client: Client) -> ExitCode {
    let rt = match super::cli_runtime() {
        Ok(rt) => rt,
        Err(code) => return code,
    };
    let socket = socket.map_or_else(phux_config::socket::default_socket_path, Path::to_owned);
    let source = Source {
        socket: &socket,
        client,
    };
    let result = source.run(&rt);
    rt.shutdown_timeout(Duration::from_millis(100));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            error!("decision: {err}");
            ExitCode::FAILURE
        }
    }
}

struct Source<'a> {
    socket: &'a Path,
    client: Client,
}

impl Source<'_> {
    fn call(&self, method: &str, params: Value) -> Result<Value> {
        Ok(super::decision::call(
            Some(self.socket),
            &self.client,
            method,
            params,
        )?)
    }

    fn snapshot(&self, inbox: &mut Inbox) -> Result<u64> {
        let mut cursor = Value::Null;
        let mut items = Vec::new();
        let mut restart = true;
        loop {
            // A concurrent writer can invalidate a continuation. Discard
            // the partial read and restart once, never retrying a mutation.
            let mut page = match self.call("decision.list", json!({"cursor":cursor})) {
                Err(_) if restart && !cursor.is_null() => {
                    restart = false;
                    items.clear();
                    cursor = Value::Null;
                    continue;
                }
                result => result?,
            };
            if cursor.is_null() {
                inbox.coverage(page["live_error"].as_str().map(str::to_owned));
            }
            let rows: Vec<Decision> = serde_json::from_value(page["items"].take())?;
            items.extend(rows);
            let next = page["next_cursor"].take();
            if next.is_null() {
                phux_work::decision::rank(&mut items);
                inbox.replace(items);
                return page["cursor"]
                    .as_u64()
                    .ok_or_else(|| "missing event cursor".into());
            }
            if next == cursor {
                return Err("decision pagination stalled".into());
            }
            cursor = next;
        }
    }

    fn run(&self, rt: &Runtime) -> Result<()> {
        let mut inbox = Inbox::default();
        loop {
            let window = {
                let _runtime = rt.enter();
                Window::open()?
            };
            if !self.interact(rt, window, &mut inbox)? {
                return Ok(());
            }
            // `interact` has dropped its raw-mode guard and stdin reader.
            if let Err(err) = self.drill(rt, inbox.selected().ok_or("selection missing")?) {
                inbox.notify(err.to_string());
            }
        }
    }

    fn interact(&self, rt: &Runtime, mut window: Window, inbox: &mut Inbox) -> Result<bool> {
        let mut live = None;
        loop {
            if live.is_none() {
                live = rt.block_on(subscribe_fleet(self.socket)).ok();
            }
            let cursor = self.snapshot(inbox)?;
            let input = rt.block_on(async {
                tokio::select! {
                    intent = window.next(inbox) => intent.map(Some),
                    () = wait_for_change(&mut live, &self.client, cursor) => Ok(None),
                }
            })?;
            match input {
                None => (),
                Some(Intent::Quit) => return Ok(false),
                Some(Intent::Drill) => return Ok(true),
                Some(Intent::Act {
                    id,
                    revision,
                    action,
                    value,
                }) => {
                    let act = Act {
                        id,
                        expected_revision: revision,
                        action,
                        value,
                        request_id: uuid::Uuid::new_v4().simple().to_string(),
                    };
                    match self.call("decision.act", serde_json::to_value(act)?) {
                        Ok(mut reply) => {
                            inbox.committed(&serde_json::from_value(reply["item"].take())?);
                        }
                        Err(err) => inbox.notify(err.to_string()),
                    }
                }
            }
        }
    }

    fn drill(&self, rt: &Runtime, row: &Decision) -> Result<()> {
        let pane = live_pane(row).ok_or("No live local pane for this decision")?;
        let id = super::native_terminal::parse_target(pane)?;
        super::attach::nested_attach_guard(self.socket).map_err(|_| "Nested attachment refused")?;
        rt.block_on(async {
            let mut conn = native::connect(self.socket).await?;
            super::decision_live::verify_drill(&mut conn, row).await?;
            let result = native::run(&mut conn, id).await;
            conn.shutdown().await;
            Ok(result?)
        })
    }
}

async fn wait_for_change(live: &mut Option<FleetSubscription>, client: &Client, cursor: u64) {
    let journal = async {
        // A missed live event or unavailable stream also heals on a level read.
        for _ in 0..6 {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let method = "decision.events";
            let page = super::decision_live::actor(method).and_then(|actor| {
                let params = json!({"after":cursor,"limit":1});
                client
                    .decision(&actor, method, params)
                    .map_err(|err| err.to_string())
            });
            if !page.is_ok_and(|page| page["cursor"].as_u64() == Some(cursor)) {
                break;
            }
        }
    };
    let Some(stream) = live else {
        return journal.await;
    };
    tokio::select! {
        () = journal => (),
        connected = live_change(stream) => {
            if !connected { *live = None }
        },
    }
}

async fn live_change(stream: &mut FleetSubscription) -> bool {
    while let Ok(Some(item)) = stream.recv_item().await {
        let relevant = match item {
            WatchItem::AgentState(_) => true,
            WatchItem::Event(event) => matches!(
                event.event,
                AgentEvent::Asked { .. }
                    | AgentEvent::ApprovalRequested { .. }
                    | AgentEvent::ApprovalDecided { .. }
                    | AgentEvent::ResourceClosed { .. }
                    | AgentEvent::JournalGap { .. }
                    | AgentEvent::SourceGap { .. }
            ),
            _ => false,
        };
        if relevant {
            return true;
        }
    }
    false
}

fn live_pane(row: &Decision) -> Option<&str> {
    if !row.id.starts_with("live:") || row.provenance.host != "local" {
        return None;
    }
    row.provenance.pane.as_deref()
}
