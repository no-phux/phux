//! What a program hears of the colours that a pane is drawn in.

use super::*;
use phux_protocol::caps::{TerminalColor, TerminalDefaultColors};

type Tried = Result<(), Box<dyn std::error::Error>>;

const DARK: TerminalColor = TerminalColor { r: 1, g: 2, b: 3 };
const LIGHT: TerminalColor = TerminalColor {
    r: 0xfb,
    g: 0xfc,
    b: 0xfd,
};

/// It asks for them, or follows the theme and hears of the next one once.
#[tokio::test(flavor = "current_thread")]
async fn a_program_that_follows_the_theme_hears_of_the_next_one_once() -> Tried {
    let mut actor = TerminalActor::new(20, 5)?.actor;
    let (_pty_output, mut pty_input) = actor.install_test_pty_channels();
    let draw = |actor: &mut TerminalActor, foreground, background| {
        let (reply, done) = oneshot::channel();
        actor.install_client_default_colors(SetDefaultColorsRequest {
            colors: TerminalDefaultColors {
                foreground,
                background,
            },
            reply,
        });
        done
    };
    draw(&mut actor, DARK, LIGHT).await?;
    let says = |actor: &TerminalActor, bytes: &[u8]| actor.terminal.borrow_mut().vt_write(bytes);
    says(&actor, b"\x1b]11;?\x1b\\");
    assert_eq!(
        pty_input.try_recv()?.bytes.as_ref(),
        b"\x1b]11;rgb:fbfb/fcfc/fdfd\x1b\\"
    );

    says(&actor, b"\x1b[?2031h\x1b[?996n");
    assert_eq!(pty_input.try_recv()?.bytes.as_ref(), b"\x1b[?997;2n");
    draw(&mut actor, LIGHT, DARK).await?;
    draw(&mut actor, LIGHT, DARK).await?;
    assert_eq!(pty_input.try_recv()?.bytes.as_ref(), b"\x1b[?997;1n");
    assert!(pty_input.try_recv().is_err(), "the same colours again");
    Ok(())
}
