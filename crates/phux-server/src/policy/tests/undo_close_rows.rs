/// `HOLD_CLOSE` and `REOPEN_CLOSED`: SIGNAL on every named Terminal, all or
/// nothing, like `CLOSE_TAB_RESOURCES`; a reopen naming none needs it
/// globally. A hold that ends the session needs TERMINATE on each session it
/// names a Terminal of, as `SESSION_KILL` does: a grant on the Terminals
/// alone is not enough. Making a session Ephemeral lets it end, so it needs
/// TERMINATE beside ORGANIZE.
fn undo_close_rows(world: &World) -> [Row; 6] {
    let (alpha, beta) = (local_id(&world.alpha), local_id(&world.beta));
    let both = vec![world.alpha.clone(), world.beta.clone()];
    let admit = [format!("signal@terminal:{alpha}"), format!("signal@terminal:{beta}")];
    let only_alpha = format!("signal@terminal:{alpha}");
    let admit: &[&str] = &[&admit[0], &admit[1]];
    let hold = |ids: &[WireResourceId], end_session| {
        command(Command::HoldClose {
            ids: ids.to_vec(),
            grace_ms: 1_000,
            end_session,
        })
    };
    let ends_alpha = format!("terminate@session:{}", world.org.session);
    let ends_beta = format!("terminate@session:{}", world.org.other_session);
    let panes = format!("*@terminal:{alpha},*@terminal:{beta}");
    let panes: Vec<&str> = panes.split(',').collect();
    let ephemeral = command(Command::SessionSetLifetime {
        operation: world.org.operation,
        session: world.org.session,
        lifetime: phux_protocol::wire::frame::SessionLifetime::Ephemeral,
    });
    let changes_alpha = format!("organize,terminate@session:{}", world.org.session);
    let changes_beta = format!("organize,terminate@session:{}", world.org.other_session);
    [
        row(ephemeral, &[&[&changes_alpha]], &[&[&changes_beta]]),
        row(hold(&both, false), &[admit], &[&[&only_alpha]]),
        row(
            hold(&both[..1], true),
            &[&[&ends_alpha], &["terminate@host"]],
            &[&[&ends_beta], &panes, &["signal@global"]],
        ),
        row(
            hold(&both, true),
            &[&[&ends_alpha, &ends_beta]],
            &[&[&ends_alpha], &panes],
        ),
        row(command(Command::ReopenClosed { ids: both }), &[admit], &[&[&only_alpha]]),
        row(
            command(Command::ReopenClosed { ids: vec![] }),
            &[&["signal@global"]],
            &[&["signal@host"], &[&only_alpha]],
        ),
    ]
}
