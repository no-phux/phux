//! The same input with delayed or suppressed server echo, not a simulated
//! keyboard animation. Run this exporter unchanged against the old default.
use crate::desk::Desk;
use crate::keys::Typed;
use crate::test_support::{self, terminal::Replica};
use rune::Runtime;

#[test]
fn predictive_echo_visual_review_frames() {
    for case in [
        ("native", (393, 852), true, true),
        ("native-small", (320, 568), true, true),
        ("native-keyboard", (393, 516), true, true),
        ("desktop-remote", (1100, 720), false, true),
        ("desktop-local", (1100, 720), false, false),
    ] {
        for light in [false, true] {
            for (setting, value) in [("default", None), ("on", Some(true)), ("off", Some(false))] {
                for echoed in [false, true] {
                    frames(case, light, setting, value, echoed);
                }
            }
        }
    }
}

fn frames(
    (name, size, native, remote): (&str, (u32, u32), bool, bool),
    light: bool,
    setting: &str,
    value: Option<bool>,
    echoed: bool,
) {
    let mut replica = Replica::plain(80, 24, 1);
    replica.feed("\u{1b}[2J\u{1b}[H");
    replica.feed(if echoed {
        "\r\nServer formats input in uppercase\r\n> "
    } else {
        "\r\nServer echo disabled\r\nPassword: "
    });
    let mut desk = test_support::window().with_phone(native);
    replica.show(&mut desk);
    desk.native = native.then(crate::mobile::Platform::test);
    desk.machines.current = remote.then(|| "test computer".to_owned());
    desk.predictive_echo = value;
    if let Some(value) = value {
        desk.labs
            .flags
            .insert(phux_config_core::labs::PREDICTIVE_ECHO.to_owned(), value);
    }
    desk.settings.theme = light.then(|| crate::theme::find("phux-light").unwrap());
    let mut rt = test_support::app(desk, (size.0 as f32, size.1 as f32), 2.0);
    rt.set_srgb_blend(true);
    test_support::drive::settle_animations(&mut rt);
    let gpu = test_support::gpu();
    let mut renderer = rune::render::Renderer::new(
        &gpu.device,
        rune::render::OFFSCREEN_FORMAT.remove_srgb_suffix(),
    );
    renderer.set_srgb_blend(true);
    let name = format!("{name}-light-{light}-{setting}-echoed-{echoed}-2x");
    let client = replica.client.clone();
    let view = replica.views[0];
    let mut capture = |rt: &mut Runtime<Desk>, stage: &str| {
        // Embedded publications have no application wake hook. Rebuild just as
        // the live client's next tick does, rather than photographing stale UI.
        rt.update(|_, _| {});
        rt.frame(1.0 / 60.0);
        let pixels = (size.0 * 2, size.1 * 2);
        let image = crate::ui::offscreen_as_app_with_renderer(gpu, &mut renderer, rt, pixels);
        test_support::snap::frame(
            "echo",
            &format!("{name}-{stage}"),
            rt,
            pixels,
            &image,
            &name,
        );
        let frame = client.acquire_view(view).unwrap();
        let row = frame.row_text(frame.cursor.row);
        if stage != "labs" {
            let drawn: String = rt.elements().into_iter().filter_map(|e| e.text).collect();
            assert!(
                drawn.contains(&row),
                "{name}/{stage}: stale drawn row {row:?}"
            );
        }
        if let Some(dir) = test_support::snap::dir("echo") {
            let data = serde_json::json!({
                "setting": value, "native": native, "remote": remote,
                "prediction_style": "Plain", "stage": stage,
                "row": row,
                "cursor": [frame.cursor.row, frame.cursor.col],
                "authoritative_output": stage == "server",
            });
            std::fs::write(
                dir.join(format!("{name}-{stage}.echo.json")),
                serde_json::to_vec_pretty(&data).unwrap(),
            )
            .unwrap();
        }
    };
    capture(&mut rt, "idle");
    rt.update(|d, _| d.send_typed(&Typed::Text("example".to_owned())));
    capture(&mut rt, "pending");
    // No guessed output becomes authoritative: only an actual publication
    // supplies the final text (and a silent application never echoes it).
    replica.feed(if echoed { "EXAMPLE" } else { "\r\nAccepted" });
    capture(&mut rt, "server");
    rt.update(|d, tx| {
        d.toggle_settings();
        d.settings_category(crate::desk::settings::Category::Labs);
        tx.instant();
    });
    test_support::drive::settle_animations(&mut rt);
    capture(&mut rt, "labs");
}
