//! Wave-8 phone polish, driven as the iPhone app is: Pane actions rows that
//! stay put, pane chips beside a hardware keyboard, and a header subtitle
//! that fits.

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

/// A first tab of one pane, then a second tab split in two, `3` shown.
fn split_second_tab() -> (Arc<Client>, Runtime<Desk>) {
    let mut arrangement = doc(LayoutNode::Leaf(id(1)));
    arrangement.add_group("2".to_owned(), id(2));
    if let Some(group) = arrangement.groups.get_mut(1) {
        group.state.tree = Some(split(2, 3));
    }
    let (client, mut rt) = native(&arrangement, 3, 1);
    rt.update(|d, _| d.select_tab(1));
    step(&mut rt);
    rt.update(|d, _| d.focus_pane(&id(3)));
    step(&mut rt);
    outbound(&client);
    (client, rt)
}

fn hardware_keyboard(rt: &mut Runtime<Desk>) {
    rt.update(|d, _| {
        if let Some(phone) = d.phone.as_mut() {
            phone.keyboard = true;
        }
    });
    crate::mobile::set_hardware_keyboard(rt, true);
    step(rt);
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

/// A split tab's pane chips stay up beside a hardware keyboard, which takes
/// no rows, as its tab chips do, in every tab.
#[test]
fn pane_chips_stay_up_beside_a_hardware_keyboard() -> Checked {
    let (_, mut rt) = split_second_tab();
    hardware_keyboard(&mut rt);
    if rt.find("phone-tab-0").is_none() {
        return Err("tab chips up".to_owned());
    }
    if rt.find("phone-pane-chip-0").is_none() {
        return Err("pane chips up beside a hardware keyboard".to_owned());
    }
    crate::mobile::keyboard(&mut rt, 300.0, 300.0);
    step(&mut rt);
    if rt.find("phone-pane-chip-0").is_some() {
        return Err("typing on glass wants the rows".to_owned());
    }
    Ok(())
}

fn detail(rt: &Runtime<Desk>) -> Result<rune::ElementInfo, String> {
    (rt.elements().into_iter())
        .find(|e| (e.key.as_deref()).is_some_and(|k| k.starts_with("phone-place-detail-")))
        .ok_or_else(|| "no subtitle".to_owned())
}

/// The header's subtitle fits on an iPhone: it doesn't repeat the place
/// the chips already show, and stays whole with them tucked away.
#[test]
fn the_header_subtitle_fits() -> Checked {
    let (_, mut rt) = split_second_tab();
    hardware_keyboard(&mut rt);
    let line = detail(&rt)?;
    let words = line.text.clone().unwrap_or_default();
    if words.contains("pane ") || words.contains("tab ") {
        return Err(format!("the chips say where: {words:?}"));
    }
    crate::mobile::keyboard(&mut rt, 300.0, 300.0);
    step(&mut rt);
    let line = detail(&rt)?;
    if line.text_cut {
        return Err(format!("cut off: {:?} {:?}", line.text, line.text_size));
    }
    Ok(())
}
