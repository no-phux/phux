//! Wave-8 phone polish, driven as the iPhone app is: Pane actions rows that
//! stay put.

use super::*;

type Checked = Result<(), String>;

fn rect(rt: &Runtime<Desk>, key: &str) -> Result<[f32; 4], String> {
    (rt.elements().into_iter())
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .map(|e| e.rect)
        .ok_or_else(|| format!("no {key}"))
}

/// `docs` on the iPhone, the last pane of the active tab shown.
fn native(doc: &ArrangementDoc, panes: usize, shown: u32) -> (Arc<Client>, Runtime<Desk>) {
    let records: Vec<_> = (1..=panes)
        .map(|n| record(u8::try_from(n).unwrap_or(1), ResourceKind::Terminal))
        .collect();
    let (client, mut rt) = fixture_on(&records, doc, true);
    rt.update(|d, _| d.focus_pane(&id(1)));
    step(&mut rt);
    rt.update(|d, _| d.native = Some(crate::mobile::Platform::test()));
    rt.update(|d, _| d.focus_pane(&id(shown)));
    step(&mut rt);
    outbound(&client);
    (client, rt)
}

fn lone() -> (Arc<Client>, Runtime<Desk>) {
    native(&doc(LayoutNode::Leaf(id(1))), 1, 1)
}

fn split_in_one_tab() -> (Arc<Client>, Runtime<Desk>) {
    native(&doc(split(1, 2)), 2, 2)
}

const STABLE: [&str; 6] = [
    "phone-show-commands",
    "phone-action-NewTerminal",
    "phone-action-NewSession",
    "phone-action-Find",
    "phone-action-Settings",
    "phone-action-CloseSession",
];

fn action_tops(rt: &mut Runtime<Desk>) -> Result<Vec<f32>, String> {
    rt.set_system_reduced_motion(true);
    rt.update(|d, tx| {
        d.open_phone_actions();
        tx.instant();
    });
    step(rt);
    STABLE.iter().map(|key| rect(rt, key).map(|r| r[1])).collect()
}

/// Pane actions keep every row where it was whatever the tab holds, so a
/// tap from memory never lands on New session instead.
#[test]
fn pane_actions_rows_stay_put_whatever_the_tab_holds() -> Checked {
    let (_, mut one) = lone();
    let (_, mut two) = split_in_one_tab();
    let (lone, split) = (action_tops(&mut one)?, action_tops(&mut two)?);
    if lone != split {
        return Err(format!("rows moved: {lone:?} vs {split:?} ({STABLE:?})"));
    }
    if !(one.elements().into_iter()).any(|e| e.key.as_deref() == Some("phone-pane-picker")) {
        return Err("Choose pane keeps its place in a lone tab".to_owned());
    }
    Ok(())
}
