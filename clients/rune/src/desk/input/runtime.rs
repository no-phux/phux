//! Clipboard commands over a native field never address the terminal behind it.
use super::{Modal, Shortcut};
use rune::{Key, KeyEvent, Mods};

mod keyboard_return;
mod scroll_keys;

#[test]
fn terminal_menu_keys_open_at_the_cursor_without_typing() {
    for (key, mods) in [
        (Key::ContextMenu, Mods::NONE),
        (Key::Function(10), Mods::SHIFT),
    ] {
        let (client, mut rt) = crate::test_support::input_fixture_showing("\x1b[4;12H");
        crate::test_support::drive::settle(&mut rt);
        let cursor = rt.state.cursor_point().expect("terminal cursor");
        rt.key(KeyEvent { key, mods });
        rt.frame(0.0);
        rt.frame(1.0);
        let at = rt.state.pointer.menu.expect("pane menu");
        assert_eq!([at.x, at.y], cursor);
        assert!(rt.find("context-menu").is_some());
        rt.key(crate::keys::plain(Key::Escape));
        rt.frame(0.0);
        assert!(rt.state.pointer.menu.is_none());
        crate::test_support::assert_no_typing(&client);
    }
}

#[test]
fn plain_f10_and_phone_shift_f10_stay_out_of_the_desktop_menu() {
    let (_, mut rt) = crate::test_support::input_fixture();
    rt.frame(0.0);
    rt.frame(1.0);
    rt.key(crate::keys::plain(Key::Function(10)));
    assert!(rt.state.pointer.menu.is_none());
    rt.state.phone.get_or_insert_default();
    rt.key(KeyEvent {
        key: Key::Function(10),
        mods: Mods::SHIFT,
    });
    assert!(rt.state.pointer.menu.is_none());
}

#[test]
fn find_clipboard_commands_cannot_escape_to_the_terminal() {
    let (client, mut rt) = crate::test_support::input_fixture();
    let board = rune::clipboard::memory();
    board.set_text("clipboard sentinel");
    rt.use_clipboard(&board);
    rt.update(|d, tx| {
        tx.instant();
        d.open_find();
        d.connection.find_query = rune::TextEdit::new("field sentinel");
        d.connection.find_query.focused = true;
    });
    rt.frame(0.0);
    rt.frame(1.0);
    let (x, y) = rt.find("find-query").expect("find field");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    assert!(rt.state.connection.find_query.focused);
    let _ = client.take_outbound();

    // On Linux these used to be native editing chords. Rune now passes
    // Ctrl+Shift+C/V/A to Desk::key; plain Ctrl+C/V/A still edit the field.
    // On macOS these extended chords must be harmless too.
    for c in ['v', 'a', 'c'] {
        rt.key(KeyEvent {
            key: Key::Command(c),
            mods: Mods {
                cmd: true,
                ctrl: true,
                shift: true,
                ..Mods::default()
            },
        });
        rt.frame(0.0);
    }
    assert_eq!(rt.state.connection.find_query.text, "field sentinel");
    // Linux also binds Shift+Insert to app Paste (Omarchy's Super+V). Off
    // macOS Rune now treats it as the field's own paste, as GTK and browsers
    // do: the clipboard goes into Find, once, and never to the terminal.
    rt.key(KeyEvent {
        key: Key::Insert,
        mods: Mods {
            shift: true,
            ..Mods::default()
        },
    });
    // Rune queues the field paste and reads the clipboard on a later frame.
    for _ in 0..3 {
        rt.frame(0.0);
    }
    let after_insert = rt.state.connection.find_query.text.clone();
    assert_eq!(
        after_insert.matches("clipboard sentinel").count(),
        usize::from(!cfg!(target_os = "macos")),
        "Shift+Insert is inert on macOS and pastes once elsewhere"
    );
    assert_eq!(
        after_insert.replacen("clipboard sentinel", "", 1),
        "field sentinel"
    );
    assert!(
        client.take_outbound().is_empty(),
        "field chord reached the terminal"
    );
    // Menu/palette dispatch shares the same modal gate on every platform.
    for action in [Shortcut::Paste, Shortcut::SelectAll, Shortcut::Copy] {
        rt.update(|d, tx| d.modal_command(Modal::FindField, action, tx));
        rt.frame(0.0);
        assert!(
            client.take_outbound().is_empty(),
            "{action:?} addressed the terminal"
        );
    }
    assert_eq!(rt.state.connection.find_query.text, after_insert);
    assert_eq!(
        board.text().as_deref().map(String::as_str),
        Some("clipboard sentinel")
    );
    assert!(rt.state.pending.is_none());
    assert!(
        client.take_outbound().is_empty(),
        "field commands sent terminal input"
    );

    // Native field editing still works, without addressing the terminal.
    rt.key(KeyEvent {
        key: Key::Command('a'),
        mods: Mods {
            cmd: true,
            ctrl: !cfg!(target_os = "macos"),
            ..Mods::default()
        },
    });
    rt.paste("native field paste");
    rt.frame(0.0);
    assert_eq!(rt.state.connection.find_query.text, "native field paste");
    assert!(client.take_outbound().is_empty());
}

#[test]
// Rune paints a field's selection as its foreground at 0.2; the test
// derives the same colour to find it, it styles nothing.
#[allow(clippy::disallowed_methods)]
#[expect(
    clippy::float_cmp,
    reason = "the renderer copies the selection colour exactly"
)]
fn native_field_ink_follows_live_themes_in_both_forms() {
    for phone in [false, true] {
        let (_, mut rt) = crate::test_support::input_fixture();
        rt.state.phone = phone.then(crate::desk::phone::Phone::default);
        rt.set_viewport(
            if phone {
                (393.0, 852.0)
            } else {
                (1100.0, 720.0)
            },
            2.0,
        );
        for theme in ["catppuccin-mocha", "catppuccin-latte"] {
            let theme = crate::theme::find(theme).expect("theme");
            rt.update(|d, tx| {
                tx.instant();
                d.settings.theme = Some(theme);
                d.palette_open = true;
                d.palette_query = rune::TextEdit::new("field ink");
                d.palette_query.focused = true;
            });
            rt.frame(0.0);
            let (x, y) = rt.find("palette-query").expect("palette field");
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.0);
            let field = crate::ui::element(&rt, "palette-query");
            let caret = field.caret.expect("focused caret");
            let ink = {
                use crate::ui::Paint;
                let input = crate::ui::tokens::theme_input(theme);
                phux_design::derive(&input, &phux_design::Params::house())
                    .text
                    .text
                    .paint()
            };
            let drawn = rt
                .instances
                .iter()
                .find(|i| {
                    // A thin terminal glyph can share this x coordinate;
                    // only the rectangle inside the field is its caret.
                    i.kind() == Some(rune::render::Kind::Rect)
                        && (i.rect[0] / 2.0 - caret[0]).abs() < 1.0
                        && i.rect[1] / 2.0 >= caret[1] - 1.0
                        && f32::midpoint(i.rect[1], i.rect[3]) <= caret[1] + caret[3] + 1.0
                        && i.rect[2] <= 4.0
                        && i.rect[3] > 10.0
                })
                .expect("drawn caret");
            // Rune draws in the space it blends in: sRGB-encoded, as a
            // window does, unless the runtime asks for linear light.
            let srgb = rt.srgb_blend();
            let paint = move |c: rune::Color| {
                if srgb {
                    c.premul_srgb(1.0)
                } else {
                    c.premul(1.0)
                }
            };
            assert_eq!(drawn.fill, paint(ink), "{} phone={phone} caret", theme.id);
            rt.key(KeyEvent {
                key: Key::Command('a'),
                mods: Mods {
                    cmd: true,
                    ctrl: !cfg!(target_os = "macos"),
                    ..Mods::default()
                },
            });
            rt.frame(0.0);
            assert!(
                rt.instances.iter().any(|i| i.fill == paint(ink.alpha(0.2))),
                "{} phone={phone} selection follows the foreground",
                theme.id
            );
        }
    }
}

#[test]
fn native_field_context_menu_edits_only_its_find_field_in_both_forms() {
    for phone in [false, true] {
        let (client, mut rt) = crate::test_support::input_fixture();
        rt.state.phone = phone.then(crate::desk::phone::Phone::default);
        rt.set_viewport(
            if phone {
                (393.0, 852.0)
            } else {
                (1100.0, 720.0)
            },
            2.0,
        );
        let board = rune::clipboard::memory();
        board.set_text("clipboard sentinel");
        rt.use_clipboard(&board);
        rt.update(|d, tx| {
            tx.instant();
            d.open_find();
            d.connection.find_query = rune::TextEdit::new("field sentinel");
            d.connection.find_query.focused = true;
        });
        rt.frame(0.0);
        // Phone stage measurement retargets its camera after the first
        // frame; advance its spring before hit-testing the Find field.
        for _ in 0..120 {
            rt.frame(1.0 / 60.0);
        }
        let (x, y) = rt.find("find-query").expect("find field");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        rt.update(|d, _| {
            d.connection
                .find_query
                .set_selection(0, d.connection.find_query.text.len());
        });
        rt.frame(0.0);
        let _ = client.take_outbound();
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        rt.frame(0.0);
        let menu = rt.popup_menu().expect("native field menu");
        assert!(menu.find("copy").expect("Copy").is_enabled());
        assert!(menu.find("paste").is_some());
        assert!(rt.state.pointer.menu.is_none(), "not the terminal's menu");
        rt.resolve_popup(Some("copy")).expect("copy the field");
        rt.frame(0.0);
        assert_eq!(
            board.text().as_deref().map(String::as_str),
            Some("field sentinel")
        );

        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        rt.frame(0.0);
        rt.resolve_popup(Some("cut")).expect("cut the field");
        rt.frame(0.0);
        assert!(rt.state.connection.find_query.text.is_empty());
        assert!(rt.state.connection.find_query.focused);
        assert!(
            client.take_outbound().is_empty(),
            "menu sent terminal input"
        );
    }
}

#[test]
fn a_cancelled_selection_drag_copies_nothing() {
    // The replica starts with a full screen; put our rows under the drag.
    let rows = format!("\x1b[2J\x1b[H{}", "selected words here\r\n".repeat(8));
    let (client, mut rt) = crate::test_support::input_fixture_showing(&rows);
    let board = rune::clipboard::memory();
    board.set_text("clipboard sentinel");
    rt.use_clipboard(&board);
    rt.state.settings.copy_on_select = true;
    rt.frame(1.0);
    rt.frame(1.0);
    let shown = rt.state.connection.shown.as_ref().unwrap();
    let view = shown.view.unwrap();
    let rect = crate::ui::element(&rt, &crate::ui::element_keys::pane_card(&shown.resource)).rect;
    let (x, y) = (rect[0] + 24.0, rect[1] + 24.0);
    for cancel in [true, false] {
        rt.pointer_down(x, y);
        rt.pointer_move(x + 160.0, y + 40.0);
        rt.frame(0.0);
        let selected = client.engine().unwrap().view_selection_text(view).unwrap();
        let mut expected = std::str::from_utf8(&selected).unwrap();
        assert!(expected.contains("selected words here"), "{expected:?}");
        if cancel {
            expected = "clipboard sentinel";
            rt.key(crate::keys::plain(Key::Escape));
        }
        rt.pointer_up(x + 160.0, y + 40.0);
        rt.frame(0.0);
        assert_eq!(board.text().unwrap().as_str(), expected, "cancel={cancel}");
        crate::test_support::assert_no_typing(&client);
    }
}

#[test]
fn a_paste_needs_the_epoch_of_the_displayed_pane() {
    let (client, mut rt) = crate::test_support::input_fixture();
    let terminal = rt.state.connection.shown.as_ref().unwrap().resource.clone();
    rt.state.connection.view_epoch = client.connection_epoch() - 1;
    let _ = client.take_outbound();
    assert_eq!(
        rt.state.deliver_paste(&terminal, "text"),
        Err("Not connected; nothing was pasted.")
    );
    assert!(rt.state.connection.pastes.is_empty());
    assert!(client.take_outbound().is_empty());
}

#[test]
fn a_paste_refused_behind_an_unresolved_one_is_not_reported_sent() {
    use phux_protocol::input::InputEvent;
    use phux_protocol::wire::frame::{Command, FrameKind};

    let (client, mut rt) = crate::test_support::input_fixture();
    rt.frame(1.0);
    let terminal = rt.state.connection.shown.as_ref().unwrap().resource.clone();
    let _ = client.take_outbound();
    assert_eq!(rt.state.deliver_paste(&terminal, "first"), Ok(()));
    let pending = rt.state.connection.pastes.clone();
    let frames = crate::test_support::sent(&client);
    let [FrameKind::Command { command, .. }] = frames.as_slice() else {
        panic!("expected one command, got {frames:?}");
    };
    let Command::ApplyInput {
        terminal_id,
        events,
        ..
    } = command
    else {
        panic!("expected acknowledged input");
    };
    assert_eq!(terminal_id, &terminal);
    let [InputEvent::Paste(paste)] = events.as_slice() else {
        panic!("expected one paste event");
    };
    assert_eq!(paste.data.as_slice(), b"first");
    // Too large to go acknowledged, so it would overtake the first raw.
    let large = "x".repeat(70 * 1024);
    assert_eq!(
        rt.state.deliver_paste(&terminal, &large),
        Err("Paste refused; nothing was written.")
    );
    assert_eq!(rt.state.connection.pastes.len(), 1, "one receipt pending");
    assert_eq!(rt.state.connection.pastes, pending);
    crate::test_support::assert_no_typing(&client);
}

/// Shift + keypad Enter reaches the terminal as keypad Enter, which a
/// shell reads as Return and the kitty protocol reports as 57414; as main
/// Enter it was the modified-Enter escape a shell types out (`;2;13~`).
#[test]
fn keypad_enter_reaches_the_terminal_as_keypad_enter() {
    use phux_protocol::input::key::{ModSet, PhysicalKey};
    use phux_protocol::wire::frame::FrameKind;
    use rune::{PhysicalInput, PhysicalKeyCode};

    for (code, key) in [
        (PhysicalKeyCode::NumpadEnter, PhysicalKey::NumpadEnter),
        (PhysicalKeyCode::Enter, PhysicalKey::Enter),
    ] {
        let (client, mut rt) = crate::test_support::input_fixture();
        let _ = client.take_outbound();
        let shift = Mods {
            shift: true,
            ..Mods::default()
        };
        // As the Mac host delivers it: the key, and Enter as the logical key.
        rt.physical_key_input(
            PhysicalInput::Key {
                key: code,
                mods: shift,
                pressed: true,
                repeat: false,
                text: None,
                consumed_mods: Mods::default(),
            },
            KeyEvent {
                key: Key::Enter,
                mods: shift,
            },
            None,
        );
        rt.frame(0.0);
        let sent: Vec<_> = crate::test_support::sent(&client)
            .into_iter()
            .filter_map(|frame| match frame {
                FrameKind::InputKey { event, .. } => Some((event.key, event.mods)),
                _ => None,
            })
            .collect();
        assert_eq!(sent, [(key, ModSet::SHIFT)], "{code:?}");
    }
}

/// Option as Meta, Left only: the left Option key sends Esc-prefixed keys
/// and the right one still types the layout's characters, as the Mac host
/// delivers them (the right Option composes before the key reaches Rune).
#[cfg(target_os = "macos")]
#[test]
fn left_only_option_is_meta_and_the_right_one_composes() -> Result<(), Box<dyn std::error::Error>> {
    use phux_config_core::rune::OptionAsMeta;
    use phux_protocol::input::key::{ModSet, PhysicalKey};
    use phux_protocol::wire::frame::FrameKind;
    use rune::{PhysicalInput, PhysicalKeyCode};

    let (client, mut rt) = crate::test_support::input_fixture();
    // As the app builds its window (`lib.rs`).
    rt.set_modifier_keys(true);
    rt.state.settings.option_as_meta = OptionAsMeta::Left;
    rt.frame(0.0);
    let _ = client.take_outbound();
    let alt = Mods {
        alt: true,
        ..Mods::default()
    };
    let physical = |key, mods, pressed, text: Option<&str>| PhysicalInput::Key {
        key,
        mods,
        pressed,
        repeat: false,
        text: text.map(str::to_owned),
        consumed_mods: Mods::default(),
    };
    let mut option_b = |side, typed: &str| -> Vec<FrameKind> {
        rt.physical_input(physical(side, alt, true, None));
        rt.frame(0.0);
        rt.physical_key_input(
            physical(PhysicalKeyCode::KeyB, alt, true, Some(typed)),
            KeyEvent {
                key: Key::Text(typed.to_owned()),
                mods: alt,
            },
            Some('b'),
        );
        rt.frame(0.0);
        rt.physical_input(physical(side, Mods::default(), false, None));
        rt.frame(0.0);
        crate::test_support::sent(&client)
    };
    let keys = |frames: Vec<FrameKind>| -> Vec<_> {
        (frames.into_iter())
            .filter_map(|frame| match frame {
                FrameKind::InputKey { event, .. } => Some(event),
                _ => None,
            })
            .collect()
    };

    let left = keys(option_b(PhysicalKeyCode::AltLeft, "b"));
    let [meta] = left.as_slice() else {
        return Err(format!("left Option+b sent {left:?}").into());
    };
    assert_eq!(
        (meta.key, meta.mods),
        (PhysicalKey::B, ModSet::ALT),
        "ESC b"
    );

    let right = keys(option_b(PhysicalKeyCode::AltRight, "∫"));
    let [composed] = right.as_slice() else {
        return Err(format!("right Option+b sent {right:?}").into());
    };
    assert_eq!(composed.text.as_deref(), Some("∫"), "{composed:?}");
    assert!(!composed.mods.contains(ModSet::ALT), "{composed:?}");
    Ok(())
}
