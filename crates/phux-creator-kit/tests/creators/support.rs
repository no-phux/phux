//! What several tests here need.

use std::future::Future;
use std::time::Duration;

use phux_core::block::{BlockKey, CreatorName, RunId};
use phux_creator_kit::{Connected, Form, Host, Link, StandInSubject, Subject, link, stand_in};
use serde_json::Value;
use tokio::sync::mpsc;

pub(crate) fn acme() -> CreatorName {
    stand_in::NAME.parse().unwrap()
}

/// Longest a test may wait. In paused time it is over the moment nothing
/// else can happen, so a test that waits for a message that never comes
/// fails at once.
pub(crate) const LONGEST: Duration = Duration::from_secs(120);

/// Run `test` where tasks may stay on their thread, in paused time.
pub(crate) fn run(test: impl Future<Output = ()>) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .unwrap();
    let waited = tokio::task::LocalSet::new().block_on(&runtime, async {
        tokio::time::timeout(LONGEST, test).await
    });
    waited.expect("it waits for something that never comes");
}

/// A host with the stand-in on it, its list done.
pub(crate) async fn connected() -> (Host, StandInSubject) {
    let host = Host::new();
    let service = StandInSubject::default();
    drop(host.connect(&acme(), service.connect()));
    listed(&host).await;
    (host, service)
}

pub(crate) async fn listed(host: &Host) {
    let listed = |host: &Host| host.listed(&acme()).then_some(());
    host.until("the stand-in listed what it has", listed)
        .await
        .unwrap();
    host.settle().await;
}

/// The block of the conversation `id`.
pub(crate) fn block(host: &Host, id: &str) -> BlockKey {
    let model = host.model();
    let external = model.external(&acme(), &id.parse().unwrap());
    external.unwrap().block
}

/// The texts of a conversation's records, with who wrote each.
pub(crate) fn said(host: &Host, block: BlockKey) -> Vec<(String, String)> {
    let records = host.log(block, "events").into_iter();
    let said = records.map(|record| {
        let by = record.by.unwrap().label.unwrap();
        (by, String::from_utf8(record.body.to_vec()).unwrap())
    });
    said.collect()
}

/// `link`, with every message in each direction passed through a function
/// that may change, drop or repeat it.
pub(crate) fn tampered(
    link_: Link,
    to_core: impl FnMut(Value) -> Vec<Value> + 'static,
    to_creator: impl FnMut(Value) -> Vec<Value> + 'static,
) -> Link {
    let (ours, theirs) = link();
    pump(link_.recv, ours.send, to_core);
    pump(ours.recv, link_.send, to_creator);
    theirs
}

/// `link`, with every line from the creator taking so long to arrive.
pub(crate) fn slow(link_: Link, each: Duration) -> Link {
    let (ours, theirs) = link();
    let Link { send, mut recv } = link_;
    pump(ours.recv, send, |line| vec![line]);
    tokio::task::spawn_local(async move {
        while let Some(line) = recv.recv().await {
            tokio::time::sleep(each).await;
            if ours.send.send(line).await.is_err() {
                return;
            }
        }
    });
    theirs
}

fn pump(
    mut from: mpsc::Receiver<String>,
    to: mpsc::Sender<String>,
    mut change: impl FnMut(Value) -> Vec<Value> + 'static,
) {
    tokio::task::spawn_local(async move {
        while let Some(line) = from.recv().await {
            for line in change(serde_json::from_str(&line).unwrap()) {
                if to.send(line.to_string()).await.is_err() {
                    return;
                }
            }
        }
    });
}

/// `host` with `subject` on it, as whatever it is.
pub(crate) async fn on(host: &Host, subject: &impl Subject) -> Connected {
    let link = subject.connect();
    let connected = match subject.form() {
        Form::Linked => host.connect_linked(&subject.creator(), link),
        Form::Outside => host.connect(&subject.creator(), link),
    };
    host.until("it listed what it has", |host| {
        host.has_listed(&connected).then_some(())
    })
    .await
    .unwrap();
    host.settle().await;
    connected
}

/// One running block of a subject that opens things.
pub(crate) async fn opened(host: &Host, subject: &impl Subject) -> (BlockKey, RunId) {
    let opens = subject.samples().opens.unwrap();
    let name = subject.creator();
    let opened = host.open(&name, &opens.flavor, opens.good, None).await;
    opened.unwrap()
}
