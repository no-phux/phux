//! What the registry knows can make blocks, including one that is not a
//! terminal and one that has gone.

use std::collections::BTreeMap;
use std::sync::Arc;

use phux_core::block::CreatorName;
use phux_creator_kit::toy::Echo;
use phux_resource::creator::Creator;
use phux_server::creators::Linked;

use crate::core::{Server, run};
use crate::puppet::settle;

#[test]
fn a_creator_that_is_not_a_terminal_is_listed_and_down_when_it_goes() {
    run(async {
        let server = Server::new();
        let echo = Arc::new(Echo::default());
        let name: CreatorName = echo.declare().name.clone();
        let (linked, said) = Linked::new(echo, BTreeMap::default(), None);
        let id = server.with(|registry, _| registry.connect_built_in(&name, linked, said.clone()));
        let pumping = server.clone();
        tokio::task::spawn_local(async move {
            loop {
                said.more().await;
                pumping.with(|registry, now| registry.listen(id, now));
            }
        });
        settle().await;
        let known = server.see(|registry| registry.known().unwrap());
        let echo = known
            .iter()
            .find(|one| one.name == name)
            .expect("it is known");
        assert!(echo.up, "it is connected");
        let declared = echo.declaration.as_ref().expect("it declared");
        assert!(
            declared
                .flavors
                .iter()
                .any(|flavor| flavor.name == Echo::flavor()),
            "its flavor comes from what it declared, not from a terminal"
        );
        assert!(
            known.iter().all(|one| one.name.as_str() != "phux.terminal"),
            "this server has no terminal creator"
        );

        server.with(|registry, _| registry.disconnected(id));
        let known = server.see(|registry| registry.known().unwrap());
        let echo = known
            .iter()
            .find(|one| one.name == name)
            .expect("it stays known");
        assert!(!echo.up, "it is down");
        assert!(echo.declaration.is_some(), "what it declared is kept");
    });
}
