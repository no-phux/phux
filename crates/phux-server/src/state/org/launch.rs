//! Host interpretation and registration of an admitted Terminal activation.

#[cfg(test)]
mod tests {
    use super::first_start_size;

    #[test]
    fn the_creators_size_seeds_only_the_first_start() {
        let sized = phux_core::TerminalLaunch {
            size: Some((213, 57)),
            ..phux_core::TerminalLaunch::default()
        };
        let first = phux_core::ActivationId::FIRST;
        assert_eq!(first_start_size(&sized, first), Some((213, 57)));
        let relaunch = first.next();
        assert_eq!(
            first_start_size(&sized, relaunch),
            None,
            "a relaunch does not start at a window long gone"
        );
        let plain = phux_core::TerminalLaunch::default();
        assert_eq!(first_start_size(&plain, first), None);
    }
}
