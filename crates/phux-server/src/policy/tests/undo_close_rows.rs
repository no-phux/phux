/// `HOLD_CLOSE` and `REOPEN_CLOSED`: SIGNAL on every named Terminal, all or
/// nothing, like `CLOSE_TAB_RESOURCES`; a reopen naming none needs it
/// globally.
fn undo_close_rows(world: &World) -> [Row; 3] {
    let (alpha, beta) = (local_id(&world.alpha), local_id(&world.beta));
    let both = vec![world.alpha.clone(), world.beta.clone()];
    let admit = [format!("signal@terminal:{alpha}"), format!("signal@terminal:{beta}")];
    let only_alpha = format!("signal@terminal:{alpha}");
    let admit: &[&str] = &[&admit[0], &admit[1]];
    let hold = command(Command::HoldClose {
        ids: both.clone(),
        grace_ms: 1_000,
        end_session: false,
    });
    [
        row(hold, &[admit], &[&[&only_alpha]]),
        row(command(Command::ReopenClosed { ids: both }), &[admit], &[&[&only_alpha]]),
        row(
            command(Command::ReopenClosed { ids: vec![] }),
            &[&["signal@global"]],
            &[&["signal@host"], &[&only_alpha]],
        ),
    ]
}
