#[cfg(test)]
fn detached_command_slots(state: &SharedState) -> std::sync::Arc<tokio::sync::Semaphore> {
    state
        .with(|s| s.config().detached_command_slots.clone())
        .unwrap_or_else(|| DETACHED_COMMANDS.clone())
}

#[cfg(test)]
mod input_receipt_capacity_tests;
#[cfg(test)]
mod native_integration_routing_tests;

#[cfg(test)]
mod route_tests {
    use super::{Route, route};
    use phux_protocol::share::ShareRequest;
    use phux_protocol::wire::frame::Command;

    #[test]
    fn a_waiting_change_feed_leaves_the_connection_free() {
        let waiting = Command::Share {
            name: "notes".to_owned(),
            request: ShareRequest::Changes {
                after: 0,
                wait_secs: 60,
                limit: 10,
            },
        };
        assert_eq!(route(&waiting, None), Route::News);
        let immediate = Command::Share {
            name: "notes".to_owned(),
            request: ShareRequest::Changes {
                after: 0,
                wait_secs: 0,
                limit: 10,
            },
        };
        assert_eq!(route(&immediate, None), Route::Handler);
    }
}
