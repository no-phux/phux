use super::*;
use std::time::Duration;

/// Terminal 1 at a `$ ` prompt with two views; the first is typed into.
fn prompt() -> (EngineHandle, Arc<Publication>, ResourceId, ViewId, ViewId) {
    let (owner, publication) = owner();
    let terminal = id(1);
    attach(&owner, &terminal, b"");
    let typed = owner
        .create_view(&owner.view_source(&terminal).unwrap())
        .unwrap();
    let other = owner
        .create_view(&owner.view_source(&terminal).unwrap())
        .unwrap();
    echo_then(&owner, &publication, &terminal, typed, b" ");
    (owner, publication, terminal, typed, other)
}

/// A view onto terminal 1 showing `$` and then `rest`, where the `$` was
/// typed and echoed: guesses draw only once the program has echoed one.
/// Live output continues at seq 3.
fn echoed_screen(rest: &[u8]) -> (EngineHandle, Arc<Publication>, ResourceId, ViewId) {
    let (owner, publication) = owner();
    let terminal = id(1);
    attach(&owner, &terminal, b"");
    let view = owner
        .create_view(&owner.view_source(&terminal).unwrap())
        .unwrap();
    echo_then(&owner, &publication, &terminal, view, rest);
    (owner, publication, terminal, view)
}

/// Each step is acquired, as a painter would: an unread view defers its
/// render, and with it the reconcile that confirms the echo.
fn echo_then(
    owner: &EngineHandle,
    publication: &Publication,
    terminal: &ResourceId,
    view: ViewId,
    rest: &[u8],
) {
    owner.predict_view_text(view, "$".to_owned()).unwrap();
    let _ = publication.acquire_view(view);
    output(owner, terminal, 1, b"$");
    let _ = publication.acquire_view(view);
    output(owner, terminal, 2, rest);
    let _ = publication.acquire_view(view);
}

#[test]
fn nothing_typed_after_enter_draws_until_the_program_echoes_again() {
    let (owner, publication, terminal, typed, _) = prompt();
    owner.predict_view_text(typed, "sudo".to_owned()).unwrap();
    assert_eq!(
        publication.acquire_view(typed).unwrap().row_text(0),
        "$ sudo"
    );
    output(&owner, &terminal, 3, b"sudo");
    owner.predict_view_text(typed, "\r".to_owned()).unwrap();
    output(&owner, &terminal, 4, b"\r\nPassword: ");
    owner
        .predict_view_text(typed, "hunter2".to_owned())
        .unwrap();
    assert_eq!(
        publication.acquire_view(typed).unwrap().row_text(1),
        "Password:",
        "a password prompt never echoes, so its keys are never drawn"
    );
}

#[test]
fn enter_ends_the_echo_evidence_even_where_nothing_is_guessed() {
    let (owner, publication, terminal, typed, _) = prompt();
    output(&owner, &terminal, 3, b"\x1b[?25l");
    owner.predict_view_text(typed, "\r".to_owned()).unwrap();
    output(&owner, &terminal, 4, b"\x1b[?25h\r\nPassword: ");
    let _ = publication.acquire_view(typed);
    owner
        .predict_view_text(typed, "hunter2".to_owned())
        .unwrap();
    assert_eq!(
        publication.acquire_view(typed).unwrap().row_text(1),
        "Password:"
    );
}

#[test]
fn a_fresh_view_waits_for_one_echo_before_drawing_guesses() {
    let (owner, publication) = owner();
    let terminal = id(1);
    attach(&owner, &terminal, b"$ ");
    let view = owner
        .create_view(&owner.view_source(&terminal).unwrap())
        .unwrap();
    owner.predict_view_text(view, "l".to_owned()).unwrap();
    assert_eq!(publication.acquire_view(view).unwrap().row_text(0), "$");
    output(&owner, &terminal, 1, b"l");
    owner.predict_view_text(view, "s".to_owned()).unwrap();
    assert_eq!(publication.acquire_view(view).unwrap().row_text(0), "$ ls");
}

#[test]
fn a_guess_draws_in_its_own_view_until_the_echo_confirms_it() {
    let (owner, publication, terminal, typed, other) = prompt();
    owner.predict_view_text(typed, "ls".to_owned()).unwrap();
    let guessed = publication.acquire_view(typed).unwrap();
    assert_eq!(guessed.row_text(0), "$ ls");
    assert_eq!((guessed.cursor.col, guessed.cursor.row), (4, 0));
    assert_eq!(publication.acquire_view(other).unwrap().row_text(0), "$");
    assert_eq!(publication.acquire(&terminal).unwrap().row_text(0), "$");
    assert!(owner.presentation_deadline().is_some());

    output(&owner, &terminal, 3, b"ls");
    for view in [typed, other] {
        assert_eq!(publication.acquire_view(view).unwrap().row_text(0), "$ ls");
    }
    assert!(
        owner.presentation_deadline().is_none(),
        "a confirmed guess leaves nothing to erase"
    );
}

#[test]
fn a_guess_the_program_never_echoes_is_erased_at_its_deadline() {
    let (owner, publication, terminal, typed, _) = prompt();
    owner
        .predict_view_text(typed, "hunter2".to_owned())
        .unwrap();
    assert_eq!(
        publication.acquire_view(typed).unwrap().row_text(0),
        "$ hunter2"
    );
    let deadline = owner.presentation_deadline().unwrap();
    assert!(
        owner
            .expire_presentation(deadline.checked_sub(Duration::from_millis(5)).unwrap())
            .is_empty(),
        "a guess inside its lifetime stays"
    );
    assert_eq!(owner.expire_presentation(deadline), vec![terminal.clone()]);
    let erased = publication.acquire_view(typed).unwrap();
    assert_eq!(erased.row_text(0), "$");
    assert_eq!((erased.cursor.col, erased.cursor.row), (2, 0));
    assert!(owner.presentation_deadline().is_none());

    // The dropped guesses no longer anchor the next one, which waits for
    // fresh echo evidence.
    output(&owner, &terminal, 3, b"\r\n> ");
    owner.predict_view_text(typed, "x".to_owned()).unwrap();
    assert_eq!(publication.acquire_view(typed).unwrap().row_text(1), ">");
    output(&owner, &terminal, 4, b"x");
    owner.predict_view_text(typed, "y".to_owned()).unwrap();
    assert_eq!(publication.acquire_view(typed).unwrap().row_text(1), "> xy");
}

#[test]
fn a_view_scrolled_into_history_draws_no_guess() {
    let (owner, publication) = owner();
    let terminal = id(1);
    attach(&owner, &terminal, b"1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n$ ");
    let view = owner
        .create_view(&owner.view_source(&terminal).unwrap())
        .unwrap();
    owner.scroll_view(view, Scroll::Row(0)).unwrap();
    let before = publication.acquire_view(view).unwrap();
    owner.predict_view_text(view, "x".to_owned()).unwrap();
    let after = publication.acquire_view(view).unwrap();
    assert_eq!(held_text(&after), held_text(&before));
    assert!(owner.presentation_deadline().is_none());
}

#[test]
fn a_program_that_hides_the_cursor_gets_no_guess() {
    let (owner, publication) = owner();
    let terminal = id(1);
    // An agent's input box: it draws its own cursor and parks the real,
    // hidden one on the row below.
    attach(&owner, &terminal, b"\x1b[?25l> \x1b[7m \x1b[0m\r\n");
    let view = owner
        .create_view(&owner.view_source(&terminal).unwrap())
        .unwrap();
    let before = publication.acquire_view(view).unwrap();
    owner.predict_view_text(view, "abc".to_owned()).unwrap();
    let after = publication.acquire_view(view).unwrap();
    assert_eq!(held_text(&after), held_text(&before));
    assert!(owner.presentation_deadline().is_none());
}

#[test]
fn a_backspace_over_echoed_text_erases_ahead_of_the_server() {
    let (owner, publication, terminal, view) = echoed_screen(b" ab");
    owner.predict_view_text(view, "\u{7f}".to_owned()).unwrap();
    let guessed = publication.acquire_view(view).unwrap();
    assert_eq!(guessed.row_text(0), "$ a");
    assert_eq!(guessed.cursor.col, 3);

    output(&owner, &terminal, 3, b"\x08 \x08");
    assert_eq!(publication.acquire_view(view).unwrap().row_text(0), "$ a");
    assert!(owner.presentation_deadline().is_none());
}

#[test]
fn typing_over_a_shell_suggestion_draws_until_the_echo_replaces_it() {
    // A grey suggestion after the cursor, as fish and zsh draw one.
    let (owner, publication, terminal, view) = echoed_screen(b" g\x1b[90mit log\x1b[0m\x1b[4G");
    owner.predict_view_text(view, "r".to_owned()).unwrap();
    assert_eq!(
        publication.acquire_view(view).unwrap().row_text(0),
        "$ grt log"
    );

    output(&owner, &terminal, 3, b"r\x1b[K");
    assert_eq!(publication.acquire_view(view).unwrap().row_text(0), "$ gr");
    assert!(owner.presentation_deadline().is_none());
}
