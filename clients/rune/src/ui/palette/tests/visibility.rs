//! A row's title stays readable beside a long trailing detail: the shared
//! palette row cap applies to words, never to chords, checks or status.

use rune::{Cx, El, Env, Runtime, col};

use super::super::rows::detail_max;
use super::super::{Grid, Rows};
use crate::addressable::Addressable;
use crate::desk::Desk;
use crate::palette::{Hit, Item, Target};
use crate::test_support::runtime;
use crate::ui::tokens::layout::OVERLAY;
use crate::ui::tokens::{Inputs, Paint, Tokens};

/// A public synthetic long host path, with the same pressure as a real one.
const LONG_DETAIL: &str = "This Mac · native-launch · /home/developer/workspaces/example-company/native-opencode-client/review-fixtures/long-project-directory/nested-project/home";

struct Fixture {
    desk: Desk,
    item: Item,
    dark: bool,
    width: f32,
}

fn view(f: &Fixture, _cx: &mut Cx<Fixture>) -> El {
    let t = Tokens::resolve(&Inputs::system(f.dark));
    let g = Grid::new(&t, false);
    let rows = Rows {
        desk: &f.desk,
        t: &t,
        grid: g,
        picked: 0,
        show_pick: true,
        ground: t.roles.layer.overlay.paint(),
        bare_themes: false,
        detail_max: detail_max(&f.desk, f.width, &t),
        shown: std::rc::Rc::from(Vec::<Addressable>::new()),
        current_terminal: None,
        current_session: None,
        kept_theme: None,
        checks: false,
    };
    let hit = Hit {
        item: f.item.clone(),
        score: 0,
        matched: Vec::new(),
    };
    col()
        .w(f.width)
        .padding(t.space.s2)
        .child(rows.row(&hit, 0))
}

fn render(item: Item, width: f32, dark: bool) -> Runtime<Fixture> {
    let mut desk = crate::test_support::window();
    desk.phone = None;
    let fixture = Fixture {
        desk,
        item,
        dark,
        width,
    };
    let mut rt = runtime(fixture, view, (width, 320.0), Env::new(dark, 2.0));
    rt.frame(0.0);
    rt.frame(0.0);
    rt
}

fn item(title: &str, detail: &str, target: Target) -> Item {
    Item {
        title: title.to_owned(),
        detail: detail.to_owned(),
        kind: "action",
        target,
    }
}

fn detail_el(rt: &Runtime<Fixture>, detail: &str) -> rune::ElementInfo {
    rt.elements()
        .into_iter()
        .find(|element| element.text.as_deref() == Some(detail))
        .unwrap_or_else(|| panic!("no text {detail:?}"))
}

fn element(rt: &Runtime<Fixture>, key: &str) -> rune::ElementInfo {
    rt.elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("no {key}"))
}

fn no_overlap(title: &rune::ElementInfo, detail: &rune::ElementInfo) {
    let title_right = title.rect[0] + title.rect[2];
    assert!(
        detail.rect[0] >= title_right - 0.5,
        "detail {:?} overlaps title {:?}",
        detail.rect,
        title.rect
    );
}

#[test]
fn a_long_new_detail_keeps_the_title_whole_and_caps_the_words() {
    let long = LONG_DETAIL;
    let rt = render(
        item(
            "New OpenCode session",
            long,
            Target::Feature("opencode:new".to_owned()),
        ),
        600.0,
        true,
    );
    let title = element(&rt, "palette-title-0");
    assert!(title.rect[2] >= 120.0, "{:?}", title.rect);
    assert!(!title.text_cut, "{title:?}");
    let detail = detail_el(&rt, long);
    let row = element(&rt, "palette-row-0");
    assert!(detail.rect[2] > 0.0, "{:?}", detail.rect);
    assert!(
        detail.rect[2] <= detail_max_here() + 0.5,
        "{:?}",
        detail.rect
    );
    assert!(
        detail.rect[0] + detail.rect[2] <= row.rect[0] + row.rect[2] + 0.5,
        "{:?} outside {:?}",
        detail.rect,
        row.rect
    );
    no_overlap(&title, &detail);
}

fn detail_max_here() -> f32 {
    600.0 * OVERLAY.palette_detail_share
}

#[test]
fn a_narrow_panel_keeps_some_title_and_still_caps_the_detail() {
    let long = LONG_DETAIL;
    let mut fixture_item = item(
        "New OpenCode session",
        long,
        Target::Feature("opencode:new".to_owned()),
    );
    fixture_item.kind = "opencode";
    let rt = render(fixture_item, 400.0, true);
    let title = element(&rt, "palette-title-0");
    assert!(title.rect[2] > 0.0, "{:?}", title.rect);
    let detail = detail_el(&rt, long);
    assert!(
        detail.rect[2] <= 400.0 * OVERLAY.palette_detail_share + 0.5,
        "{:?}",
        detail.rect
    );
}

#[test]
fn a_long_resume_detail_keeps_a_readable_title() {
    let rt = render(
        item(
            "Resume OpenCode: Fix the reconnect banner and timeline scrollback",
            "Studio Mac · a-very-long-session-name-that-keeps-going",
            Target::Feature("opencode:resume:@41".to_owned()),
        ),
        600.0,
        false,
    );
    let title = element(&rt, "palette-title-0");
    assert!(title.rect[2] >= 120.0, "{:?}", title.rect);
    // A 66-char title may truncate here; its readable prefix is the contract.
    assert!(
        title.text_cut,
        "the oversized title truncates, not vanishes"
    );
    let detail = detail_el(
        &rt,
        "Studio Mac · a-very-long-session-name-that-keeps-going",
    );
    assert!(
        detail.rect[2] <= detail_max_here() + 0.5,
        "{:?}",
        detail.rect
    );
    no_overlap(&title, &detail);
}

#[test]
fn a_short_resume_detail_keeps_its_whole_title() {
    let rt = render(
        item(
            "Resume OpenCode: Fix reconnect",
            "Studio Mac · a-very-long-session-name-that-keeps-going",
            Target::Feature("opencode:resume:@41".to_owned()),
        ),
        600.0,
        false,
    );
    let title = element(&rt, "palette-title-0");
    assert!(title.rect[2] >= 120.0, "{:?}", title.rect);
    assert!(!title.text_cut, "{title:?}");
}

#[test]
fn a_terminal_keeps_its_at_readout_beside_a_long_session() {
    let detail = "a very long session name that keeps going · @42";
    let rt = render(
        item(
            "A long terminal title that still reads",
            detail,
            Target::Terminal {
                id: phux_protocol::ids::ResourceId::local(42),
                session: "a very long session name that keeps going".to_owned(),
            },
        ),
        600.0,
        true,
    );
    let title = element(&rt, "palette-title-0");
    assert!(title.rect[2] >= 120.0, "{:?}", title.rect);
    let at = detail_el(&rt, "@42");
    assert!(at.rect[2] > 0.0, "{:?}", at.rect);
    no_overlap(&title, &at);
}

#[test]
fn a_path_row_keeps_a_positive_title_at_the_narrow_paths_width() {
    let parent = "/home/developer/workspaces/example-company/native-opencode-client/review-fixtures/long-project-directory";
    let rt = render(
        item(
            "a/very/long/directory/name/that/keeps/going",
            parent,
            Target::Path("/a/very/long/directory/name/that/keeps/going".to_owned()),
        ),
        460.0,
        true,
    );
    let title = element(&rt, "palette-title-0");
    assert!(title.rect[2] >= 120.0, "{:?}", title.rect);
    let detail = detail_el(&rt, parent);
    assert!(
        detail.rect[2] <= 460.0 * OVERLAY.palette_detail_share + 0.5,
        "{:?}",
        detail.rect
    );
    no_overlap(&title, &detail);
}

#[test]
fn a_document_row_keeps_its_positive_id_smoke() {
    let detail = "a very long document session name · @42 · Read-only mirror";
    let mut document = item(
        "A document whose title still reads",
        detail,
        Target::Terminal {
            id: phux_protocol::ids::ResourceId::local(42),
            session: "a very long document session name".to_owned(),
        },
    );
    document.kind = "document";
    let rt = render(document, 600.0, true);
    let title = element(&rt, "palette-title-0");
    assert!(title.rect[2] > 0.0, "{:?}", title.rect);
    let shown = detail_el(&rt, detail);
    assert!(shown.rect[2] > 0.0, "{:?}", shown.rect);
    assert!(
        shown
            .text
            .as_deref()
            .is_some_and(|text| text.contains("@42"))
    );
}

#[test]
fn chords_stay_whole_and_short_details_stay_short() {
    let command = (crate::keys::COMMANDS.iter())
        .find(|command| command.listed && !command.chords().is_empty())
        .expect("a listed chord");
    let chord = item(
        command.label().as_str(),
        &command.hint(),
        Target::Action(command.action),
    );
    assert!(
        super::super::details_keys(&chord, &crate::keys::Keymap::default()),
        "{chord:?}"
    );
    let rt = render(chord.clone(), 600.0, true);
    let title = element(&rt, "palette-title-0");
    assert!(title.rect[2] >= 120.0, "{:?}", title.rect);
    let keys = detail_el(&rt, &chord.detail);
    assert!(keys.rect[2] > 0.0, "{:?}", keys.rect);
    assert!(!keys.text_cut, "{keys:?}");

    // A narrow desktop keeps the chord whole and some title.
    let narrow = render(chord.clone(), 400.0, true);
    assert!(element(&narrow, "palette-title-0").rect[2] > 0.0);
    let keys = detail_el(&narrow, &chord.detail);
    assert!(keys.rect[2] > 0.0, "{:?}", keys.rect);
    assert!(!keys.text_cut, "{keys:?}");

    let short = "budget · @1";
    let rt = render(
        item(
            "A short terminal row",
            short,
            Target::Terminal {
                id: phux_protocol::ids::ResourceId::local(1),
                session: "budget".to_owned(),
            },
        ),
        600.0,
        true,
    );
    let title = element(&rt, "palette-title-0");
    assert!(title.rect[2] >= 120.0, "{:?}", title.rect);
    let detail = detail_el(&rt, "@1");
    assert!(detail.rect[2] > 0.0, "{:?}", detail.rect);
    assert!(
        detail.rect[2] <= 600.0 * OVERLAY.palette_detail_share + 0.5,
        "short detail stays short: {:?}",
        detail.rect
    );
}

#[test]
fn the_share_is_a_proportional_cap_and_phone_rows_keep_none() {
    let t = Tokens::resolve(&Inputs::system(true));
    let mut desk = crate::test_support::window();
    assert!((detail_max(&desk, 600.0, &t) - 600.0 * OVERLAY.palette_detail_share).abs() < 0.01);
    desk.pointer.window = [400.0, 480.0];
    let narrow = 400.0 - 2.0 * t.space.s3;
    assert!((detail_max(&desk, 600.0, &t) - narrow * OVERLAY.palette_detail_share).abs() < 0.01);
    desk.phone = Some(crate::desk::phone::Phone::default());
    assert_eq!(detail_max(&desk, 600.0, &t), 0.0);
}
