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
    STABLE
        .iter()
        .map(|key| rect(rt, key).map(|r| r[1]))
        .collect()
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
    let words = line.text.unwrap_or_default();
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

fn title(rt: &Runtime<Desk>) -> Option<String> {
    (rt.elements().into_iter())
        .filter_map(|e| e.key)
        .find_map(|k| k.strip_prefix("phone-place-title-").map(str::to_owned))
}

/// While the pane on screen asks, the header names what it asks now, not
/// the title the agent gave its first task.
#[test]
fn an_asking_pane_is_titled_by_its_current_question() -> Checked {
    let (_, mut rt) = lone();
    let named = title(&rt);
    for text in [
        "Create probe-phux.txt?",
        "Create probe-phux2.txt?\nAllow once",
    ] {
        let asked = phux_client_runtime::control::Event::AgentAsked {
            terminal_id: id(1),
            question_id: format!("q-{text}"),
            text: text.to_owned(),
            suggestions: Vec::new(),
            waiting_seconds: None,
            resource: None,
        };
        rt.update(|d, _| {
            d.activities.apply(&asked, &[]);
        });
        step(&mut rt);
    }
    let asking = title(&rt);
    if asking.as_deref() != Some("Create probe-phux2.txt?") {
        return Err(format!("the current ask titles the pane: {asking:?}"));
    }
    let answered = phux_client_runtime::control::Event::AgentAskedState {
        terminal_id: id(1),
        asked: false,
    };
    rt.update(|d, _| {
        d.activities.apply(&answered, &[]);
    });
    step(&mut rt);
    if title(&rt) != named {
        return Err(format!("answered, its own name again: {:?}", title(&rt)));
    }
    Ok(())
}

fn texts(rt: &Runtime<Desk>) -> Vec<String> {
    (rt.elements().into_iter()).filter_map(|e| e.text).collect()
}

/// About on the phone lists the app, the device and its system and the
/// computer's phux, copies them in one tap, opens What's new, and says
/// nothing of desktop binaries.
#[test]
fn about_lists_versions_copies_them_and_opens_whats_new() -> Checked {
    let (client, mut rt) = lone();
    rt.update(|d, _| {
        if let Some(native) = d.native.as_mut() {
            native.app = Some("phux 0.4.137".to_owned());
            native.device = Some("iPhone18,1 · iOS 27.2.1".to_owned());
        }
    });
    // The server's answer to the window's whoami watch.
    step(&mut rt);
    let whoami = serde_json::json!({
        "schema_version": 1, "principal": null, "credential_id": null,
        "auth_route": "bearer-quic", "peer_uid": null,
        "serving_user": {"uid": 1000, "name": "field"},
        "host": "fr-host", "server_version": "0.181.0",
    });
    client
        .feed(FrameKind::MetadataChanged {
            scope: phux_protocol::wire::frame::Scope::Global,
            key: phux_protocol::wire::frame::WHOAMI_KEY.to_owned(),
            value: Some(whoami.to_string().into_bytes()),
            actor: None,
        })
        .map_err(|e| format!("{e:?}"))?;
    step(&mut rt);
    rt.update(|d, tx| {
        d.toggle_settings();
        d.settings_category(crate::desk::SettingsCategory::About);
        tx.instant();
    });
    step(&mut rt);
    let words = texts(&rt);
    let lines = ["iPhone18,1 · iOS 27.2.1", "fr-host · phux 0.181.0"];
    for line in lines {
        if !words.iter().any(|w| w == line) {
            return Err(format!("About lists {line:?}: {words:?}"));
        }
    }
    if words.iter().any(|w| w.contains("desktop binary")) {
        return Err("no desktop words on a phone".to_owned());
    }
    if !rt.accessibility_action("about-copy", rune::a11y::Action::Click, None) {
        return Err("Copy version info".to_owned());
    }
    rt.frame(1.0);
    let write = rt.copy_request.take();
    let copied = write.as_ref().map_or_default(|w| w.content().text());
    if !lines.iter().all(|line| copied.contains(line)) {
        return Err(format!("copied: {copied:?}"));
    }
    if !rt.accessibility_action("about-news", rune::a11y::Action::Click, None) {
        return Err("What's new".to_owned());
    }
    step(&mut rt);
    if !rt.state.news.open {
        return Err("What's new opens".to_owned());
    }
    Ok(())
}

/// "Copied" after a long press is one small pill over the top row, not a
/// card over the first three.
#[test]
fn copied_is_a_small_pill_off_the_first_rows() -> Checked {
    let (_, mut rt) = lone();
    rt.update(|d, _| d.say(crate::desk::NoticeKind::Info, "Copied"));
    step(&mut rt);
    if rt.find("toast-glass").is_some() {
        return Err("no card".to_owned());
    }
    let [_, _, w, h] = rect(&rt, "toast-pill")?;
    if w >= 200.0 || h > 48.0 {
        return Err(format!("small: {w}×{h}"));
    }
    Ok(())
}
