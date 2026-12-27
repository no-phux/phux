//! Turns a [`crate::policy::enforce`] denial into the reply
//! `docs/remote.md#who-can-do-what` asks for: a correlated frame or
//! command gets its correlated `PERMISSION_DENIED`; an uncorrelated one is
//! dropped with at most one `ERROR` per second; the connection stays up. The
//! reply names no subject and no rule, except that a watch of a window or
//! display the caller could otherwise see names the class grant it lacks
//! (`docs/authority.md`).

#[cfg(test)]
mod tests {
    use super::*;

    /// A denied `PATH_QUERY` gets its own correlated refusal, so the picker
    /// that sent it resolves instead of waiting on a reply.
    #[test]
    fn denied_path_query_answers_with_permission_denied_path_results() {
        let frame = FrameKind::PathQuery {
            request_id: 42,
            root: "/srv".to_owned(),
            query: "x".to_owned(),
            recursive: true,
            host: None,
        };
        assert_eq!(
            native_refusal(&frame),
            Some(FrameKind::PathResults {
                request_id: 42,
                result: Err(PathQueryError {
                    root: "/srv".to_owned(),
                    code: PathErrorCode::PermissionDenied,
                    message: DENIED.to_owned(),
                }),
            })
        );
    }
}

#[cfg(test)]
mod live_limit {
    use phux_protocol::share::ShareRequest;
    use phux_protocol::wire::frame::Command;

    #[test]
    fn a_live_bulk_limit_holds_the_removal() {
        let state = crate::state::SharedState::new();
        let door = state.with(|server| server.federation().adopter().share().clone());
        let cfg = phux_config::ShareCfg {
            bulk_delete_limit: 0,
            ..phux_config::ShareCfg::default()
        };
        door.set_config_reader(move || Ok((cfg.clone(), Vec::new())));
        let command = Command::Share {
            name: "notes".to_owned(),
            request: ShareRequest::Rm {
                path: "note".to_owned(),
                base_rev: None,
            },
        };
        assert!(
            super::share_bulk_hold(&state, crate::state::ClientId(7), &command),
            "a live limit of 0 must hold the removal"
        );
    }

    #[test]
    fn a_non_share_command_is_not_held_without_a_reader() {
        let state = crate::state::SharedState::new();
        let command = Command::GetState {
            scope: phux_protocol::wire::frame::StateScope::Server,
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let started = std::time::Instant::now();
        let held = runtime.block_on(async {
            super::share_bulk_hold(&state, crate::state::ClientId(3), &command)
        });
        assert!(!held, "a non-share command was held");
        assert!(
            started.elapsed() < std::time::Duration::from_secs(1),
            "the check waited {:?}",
            started.elapsed()
        );
    }
}
