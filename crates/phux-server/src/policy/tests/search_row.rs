/// `SEARCH` over two panes: one that the grant does not cover is skipped,
/// and a grant that covers neither is refused.
fn search_row(world: &World) -> Row {
    let beta = format!("observe@terminal:{}", local_id(&world.beta));
    row(
        command(search(vec![world.alpha.clone(), world.beta.clone()])),
        &[&[&beta], &["observe@host:h"]],
        &[&["inventory,create,bind,input,signal@global"]],
    )
}
