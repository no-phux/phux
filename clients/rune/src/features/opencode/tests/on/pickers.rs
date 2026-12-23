//! The composer's agent and model pickers: they list what the session's
//! OpenCode server offers for its directory, show what the session runs
//! with, and send the next prompt with the pick, which goes once OpenCode
//! runs with it.

use opencode_kit::client::{Incoming, Write};
use opencode_kit::model::{ModelRef, SessionInfo};
use opencode_pickers::{Kind, PickerHost as _};
use rune::{Key, Mods};
use serde_json::json;
use session_view::composer::ComposerHost;

use super::super::super::live::catalog::Catalog;
use super::writes::{Lanes, key, press, type_text, writing};
use super::*;

const URL: &str = "http://127.0.0.1:9";
const DIR: &str = "/work/phux";

/// What the fixture server says the session runs with.
pub(super) fn info(agent: &str, model: &str) -> Incoming {
    Incoming::Info(SessionInfo {
        id: NATIVE.into(),
        title: "Embed the timeline".into(),
        directory: DIR.into(),
        agent: opencode_kit::model::intern_agent_opt(agent),
        model: Some(std::sync::Arc::new(ModelRef {
            id: model.to_owned(),
            provider: "anthropic".to_owned(),
            variant: String::new(),
        })),
        ..SessionInfo::default()
    })
}

/// The fixture server's catalog for [`DIR`]: two agents, and two models of
/// which only one reads images.
pub(super) fn catalog() -> Catalog {
    let model = |id: &str, name: &str, inputs: &[&str]| {
        json!({
            "id": id,
            "providerID": "anthropic",
            "name": name,
            "capabilities": { "input": inputs, "tools": true },
            "limit": { "context": 200_000, "output": 64_000 },
            "variants": [{ "id": "high" }],
        })
    };
    Catalog {
        directory: DIR.to_owned(),
        providers: Some(json!([{ "id": "anthropic", "name": "Anthropic" }])),
        models: Some(json!([
            model("sonnet", "Sonnet", &["text", "image", "pdf"]),
            model("haiku", "Haiku", &["text"]),
        ])),
        agents: Some(json!([
            { "id": "build", "mode": "primary" },
            { "id": "plan", "mode": "primary" },
            { "id": "explore", "mode": "subagent" },
        ])),
        config: None,
        commands: None,
    }
}

/// [`writing`], the session running `build` on Sonnet, its catalog read.
pub(super) fn picking(dark: bool) -> (Replica, Runtime<Desk>, Lanes) {
    with_catalog(dark, catalog())
}

fn with_catalog(dark: bool, offered: Catalog) -> (Replica, Runtime<Desk>, Lanes) {
    let (replica, mut rt, lanes) = writing(dark);
    lanes.say(&mut rt, info("build", "sonnet"));
    let (to, asked) = rt.state.features.opencode.live.catalog_lane(URL);
    assert_eq!(
        asked,
        [DIR],
        "the catalog is read for the session's directory"
    );
    to.send(offered).unwrap();
    settle(&mut rt);
    (replica, rt, lanes)
}

fn prompt_of(write: &Write) -> &opencode_kit::client::Prompt {
    match write {
        Write::Send { prompt, .. } => prompt,
        _ => panic!("not a prompt"),
    }
}

#[test]
fn the_pickers_show_what_the_session_runs_with_from_its_servers_catalog() {
    let (_replica, rt, _lanes) = picking(true);
    let desk = &rt.state;
    assert_eq!(
        desk.pickers().catalog.agents[..],
        ["build", "plan"],
        "subagents aren't picked"
    );
    assert_eq!(desk.pickers().catalog.models.len(), 2);
    let words = texts(&rt);
    assert!(words.contains("Build"), "{words}");
    assert!(words.contains("Sonnet"), "{words}");
    assert!(rt.find("agent").is_some() && rt.find("model").is_some());
    assert!(rt.find("add").is_some(), "the attach button");
}

#[test]
fn narrow_desktop_choices_visual_review_frames() {
    let mut offered = catalog();
    let name = "Sonnet Extended Context for Production Engineering";
    offered.models.as_mut().unwrap()[0]["name"] = json!(name);
    let (_replica, mut rt, lanes) = with_catalog(true, offered);
    press(&mut rt, "prompt");
    type_text(&mut rt, "plan it");
    let wide = rt.viewport();
    let narrow = (320.0, 640.0);
    rt.set_viewport(narrow, crate::test_support::SCALE);
    settle(&mut rt);
    let mut edge = 0.0;
    for key in ["add", "agent", "model", "effort", "submit"] {
        let button = crate::ui::element(&rt, key);
        let [x, _, w, h] = button.visible;
        assert!(x >= edge && w >= 28.0 && h >= 28.0, "{button:?}");
        edge = x + w;
    }
    let model = crate::ui::element(&rt, "model");
    assert_eq!(model.label, Some(format!("Model: {name}")));
    snap(
        &mut rt,
        "opencode-pickers-narrow",
        "Long model in a narrow desktop composer",
    );
    press(&mut rt, "agent");
    press(&mut rt, "option-plan");
    rt.set_viewport(wide, crate::test_support::SCALE);
    settle(&mut rt);
    assert!(rt.find("model-name").is_some(), "full desktop model chip");
    assert!(texts(&rt).contains("Plan"));
    rt.set_viewport(narrow, crate::test_support::SCALE);
    settle(&mut rt);
    assert_eq!(crate::ui::element(&rt, "model").label, model.label);
    assert_eq!(rt.state.composer_edit().text, "plan it");
    press(&mut rt, "submit");
    let sent = lanes.taken();
    assert_eq!(sent.len(), 1);
    assert_eq!(prompt_of(&sent[0]).agent.as_deref(), Some("plan"));
}

#[test]
fn phone_drawers_choose_the_next_prompts_agent_model_and_effort() {
    let (_replica, mut rt, writes, said) = super::phone::phone_timeline();
    phone_catalog(&mut rt, &said);
    press(&mut rt, "prompt");
    type_text(&mut rt, "plan it");
    rt.set_viewport((320.0, 568.0), crate::test_support::SCALE);
    settle(&mut rt);
    for (kind, option) in [
        (Kind::Agent, "option-plan"),
        (Kind::Model, "option-anthropic:haiku"),
        (Kind::Effort, "option-high"),
    ] {
        let trigger = crate::ui::element(&rt, kind.key());
        assert!(
            trigger.visible[2] >= 44.0 && trigger.visible[3] >= 44.0,
            "{trigger:?}"
        );
        press(&mut rt, kind.key());
        assert_eq!(rt.state.pickers().open(), Some(kind));
        assert!(rt.find("picker-drawer").is_some());
        if kind == Kind::Model {
            press(&mut rt, "picker-search");
            type_text(&mut rt, "haiku");
            assert!(rt.find("option-anthropic:sonnet").is_none());
        }
        press(&mut rt, option);
        assert_eq!(rt.state.pickers().open(), None);
        assert_eq!(rt.state.composer_edit().text, "plan it");
    }
    assert!(writes.try_recv().is_err());
    press(&mut rt, "opencode-phone-send");
    let write = writes.try_recv().unwrap();
    let prompt = prompt_of(&write);
    assert_eq!(prompt.agent.as_deref(), Some("plan"));
    let model = prompt.model.as_ref().unwrap();
    assert_eq!(model.id, "haiku");
    assert_eq!(model.variant, "high");
}

pub(super) fn phone_catalog(rt: &mut Runtime<Desk>, said: &std::sync::mpsc::Sender<Incoming>) {
    said.send(info("build", "sonnet")).unwrap();
    settle(rt);
    let (to, asked) = rt.state.features.opencode.live.catalog_lane(URL);
    assert_eq!(asked, [DIR]);
    to.send(catalog()).unwrap();
    settle(rt);
}

#[test]
fn a_pick_rides_on_the_next_prompt_and_goes_once_the_server_runs_it() {
    let (_replica, mut rt, lanes) = picking(false);
    press(&mut rt, "agent");
    assert_eq!(rt.state.pickers().open(), Some(Kind::Agent));
    assert!(crate::features::opencode::owns_keys(&rt.state));
    press(&mut rt, "option-plan");
    assert_eq!(rt.state.pickers().open(), None);
    press(&mut rt, "model");
    assert_eq!(rt.state.pickers().open(), Some(Kind::Model));
    press(&mut rt, "option-anthropic:haiku");
    assert_eq!(rt.state.pickers().open(), None);
    assert!(texts(&rt).contains("Plan") && texts(&rt).contains("Haiku"));

    press(&mut rt, "prompt");
    type_text(&mut rt, "plan it");
    key(&mut rt, Key::Enter, Mods::default());
    let writes = lanes.taken();
    let prompt = prompt_of(&writes[0]);
    assert_eq!(prompt.agent.as_deref(), Some("plan"));
    assert_eq!(prompt.model.as_ref().map(|m| m.id.as_str()), Some("haiku"));
    let id = prompt.id.clone().unwrap();

    // The server switches the session, then takes the prompt.
    lanes.event(
        &mut rt,
        "session.agent.selected",
        json!({ "sessionID": NATIVE, "agent": "plan" }),
    );
    lanes.event(
        &mut rt,
        "session.model.selected",
        json!({ "sessionID": NATIVE, "model": { "id": "haiku", "providerID": "anthropic" } }),
    );
    lanes.say(
        &mut rt,
        Incoming::PromptAccepted {
            session: NATIVE.to_owned(),
            id,
        },
    );
    assert!(
        rt.state.pickers().selections.get(NATIVE).is_none(),
        "the session runs with it now"
    );
    assert!(texts(&rt).contains("Plan") && texts(&rt).contains("Haiku"));

    // With nothing picked, the next prompt switches nothing.
    rt.update(|d, tx| {
        *ComposerHost::composer_edit_mut(d) = rune::TextEdit::new("go on");
        d.composer_send(tx);
    });
    let writes = lanes.taken();
    let prompt = prompt_of(&writes[0]);
    assert_eq!((prompt.agent.as_ref(), prompt.model.as_ref()), (None, None));
}

#[test]
fn a_refused_prompt_keeps_its_pick_and_escape_closes_a_picker() {
    let (_replica, mut rt, lanes) = picking(true);
    press(&mut rt, "agent");
    key(&mut rt, Key::Escape, Mods::default());
    assert_eq!(rt.state.pickers().open(), None, "Escape closes it");
    press(&mut rt, "agent");
    press(&mut rt, "option-plan");
    rt.update(|d, tx| {
        *ComposerHost::composer_edit_mut(d) = rune::TextEdit::new("plan it");
        d.composer_send(tx);
    });
    let id = prompt_of(&lanes.taken()[0]).id.clone().expect("an id");
    let error = super::writes::refused(400, &format!("/api/session/{NATIVE}/prompt"));
    let session = NATIVE.to_owned();
    lanes.say(&mut rt, Incoming::SendFailed { session, id, error });
    let pick = rt.state.pickers().selections.get(NATIVE).cloned();
    assert_eq!(pick.map(|p| p.agent), Some("plan".to_owned()));
}

#[test]
fn a_catalog_that_came_incomplete_is_read_again_when_a_picker_opens_or_soon_after() {
    let (_replica, mut rt, lanes) = writing(true);
    lanes.say(&mut rt, info("build", "sonnet"));
    let (to, _) = rt.state.features.opencode.live.catalog_lane(URL);
    to.send(Catalog {
        directory: DIR.to_owned(),
        ..Catalog::default()
    })
    .unwrap();
    settle(&mut rt);
    let (_, asked) = rt.state.features.opencode.live.catalog_lane(URL);
    assert!(asked.is_empty(), "not again at once");
    let picks = &rt.state.features.opencode.compose.picks;
    assert!(picks.next_retry().is_some(), "but again soon");
    // No agents listed, so no agent menu: the model picker opens instead.
    press(&mut rt, "model");
    let (to, asked) = rt.state.features.opencode.live.catalog_lane(URL);
    assert_eq!(asked, [DIR]);
    to.send(catalog()).unwrap();
    settle(&mut rt);
    let picks = &rt.state.features.opencode.compose.picks;
    assert_eq!(picks.next_retry(), None, "a whole catalog is kept");
    assert_eq!(rt.state.pickers().catalog.agents[..], ["build", "plan"]);
}

/// The agent menu and the model dialog open over the composer, in dark and
/// light.
#[test]
fn opencode_pickers_visual_review_frames() {
    for (tag, dark) in [("dark", true), ("light", false)] {
        for (kind, trigger) in [("agent", "agent"), ("model", "model")] {
            let (_replica, mut rt, _lanes) = picking(dark);
            press(&mut rt, trigger);
            for _ in 0..4 {
                settle(&mut rt);
            }
            snap(
                &mut rt,
                &format!("opencode-pickers-{kind}-{tag}"),
                &format!("the composer's {kind} picker open over an OpenCode pane"),
            );
        }
    }
}
