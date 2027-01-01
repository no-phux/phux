use super::*;

/// `defaults.history-bytes` reaches libghostty and binds.
#[test]
fn configured_history_bytes_decides_retained_scrollback() {
    fn retained_rows(bytes: u32) -> usize {
        let bundle = TerminalActor::build_with_token(
            200,
            50,
            None,
            phux_config_core::limits::ScrollbackLimits::new(500_000, bytes),
            CancellationToken::new(),
        )
        .expect("actor");
        {
            let mut terminal = bundle.actor.terminal.borrow_mut();
            for row in 0..40_000 {
                terminal.vt_write(format!("scrollback row {row}\r\n").as_bytes());
            }
        }
        let canonical = bundle.actor.terminal.borrow();
        let rows = canonical
            .try_terminal()
            .expect("no capture in flight")
            .scrollback_rows()
            .expect("retained scrollback rows");
        drop(canonical);
        bundle.token.cancel();
        rows
    }

    let shallow = retained_rows(2 * 1024 * 1024);
    let shipped = retained_rows(phux_config_core::limits::DEFAULT_HISTORY_BYTES);
    assert!(
        shallow > 0,
        "a 2 MiB byte bound must still retain history, saw {shallow}",
    );
    assert!(
        shipped > shallow * 4,
        "the shipped 10 MiB bound (5x) must retain proportionally more history: \
         {shallow} -> {shipped}",
    );
}
