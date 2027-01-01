//! A guest's browser at the door: a ticket and a secret, and then the secret.

use phux_core::block::{BlockKey, HostKey};

use super::*;
use crate::workload::tickets::{Invite, May, end_guest, invite_to_browser};

type Tested = Result<(), Box<dyn std::error::Error>>;

struct Door {
    listener: WsListener,
    addr: SocketAddr,
    registry: std::path::PathBuf,
    tokens: std::path::PathBuf,
    _dir: tempfile::TempDir,
}

impl Door {
    /// As a server has it that asks everybody else for a certificate.
    async fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let dir = crate::test_support::private_tempdir();
        let registry = dir.path().join("workload-keys");
        let tokens = dir.path().join("remote-tokens");
        let store = crate::auth::ReloadingTokenStore::load(tokens.clone())?;
        let records = crate::workload::ReloadingWorkloadRegistry::load(registry.clone())?;
        let listener =
            WsListener::loopback_with_records(Arc::new(store), Arc::new(records)).await?;
        let addr = listener.local_addr()?;
        Ok(Self {
            listener,
            addr,
            registry,
            tokens,
            _dir: dir,
        })
    }

    /// Gives the id of the guest and the ticket.
    fn invites(&self) -> Result<(String, String), Box<dyn std::error::Error>> {
        let whom = Invite {
            host: HostKey::from_bytes([1; 16]),
            block: BlockKey::from_bytes([7; 16]),
            called: "plan".to_owned(),
            may: May::Type,
            name: Some("Ana".to_owned()),
        };
        let made = invite_to_browser(&self.registry, &self.tokens, &whom, 3600, 600)?;
        Ok((made.id, made.secret_hex))
    }

    async fn refuses(&self, request: Request) {
        let (error, response) = refused_handshake(&self.listener, self.addr, request).await;
        assert_generic_unauthorized(response);
        assert!(error.ends_with(&format!("(source_ip={})", self.addr.ip())));
    }

    async fn lets_in(&self, protocols: &str) -> crate::auth::ConnectionIdentity {
        let request = browser_request(self.addr, protocols);
        let (_, who, response) = exchange(&self.listener, self.addr, request, &[]).await;
        assert_eq!(response.headers()["sec-websocket-protocol"], "phux.v1");
        who
    }
}

#[tokio::test]
async fn a_ticket_lets_one_tab_in_and_the_tab_comes_again() -> Tested {
    let door = Door::new().await?;
    let (guest, ticket) = door.invites()?;
    let (tab, other) = (hex::encode([5; 32]), hex::encode([6; 32]));
    let first = format!("phux.v1, phux.ticket.{ticket}, phux.bearer.{tab}");

    // None of these uses it up.
    for protocols in [
        format!("phux.v1, phux.bearer.{ticket}"),
        format!("phux.v1, phux.bearer.{tab}"),
        format!("phux.v1, phux.ticket.{ticket}"),
        format!("phux.ticket.{ticket}, phux.bearer.{tab}"),
        format!("phux.v1, phux.ticket.{ticket}, phux.bearer.{ticket}"),
        format!("phux.v1, phux.ticket.{ticket}, phux.bearer.short"),
        format!("phux.v1, phux.ticket.{other}, phux.bearer.{tab}"),
        format!("{first}, phux.ticket.{ticket}"),
    ] {
        door.refuses(browser_request(door.addr, &protocols)).await;
    }
    let mut program = bearer_request(door.addr, &tab);
    let carried = format!("phux.v1, phux.ticket.{ticket}").parse()?;
    program
        .headers_mut()
        .insert("sec-websocket-protocol", carried);
    door.refuses(program).await;

    let who = door.lets_in(&first).await;
    let credential = who.credential.as_ref().ok_or("no credential")?;
    assert_eq!(credential.subject.as_deref(), Some("Ana (guest)"));
    assert!(who.bearer.is_some(), "kept for live revocation");
    door.lets_in(&first).await;
    door.lets_in(&format!("phux.v1, phux.bearer.{tab}")).await;
    let second = format!("phux.v1, phux.ticket.{ticket}, phux.bearer.{other}");
    door.refuses(browser_request(door.addr, &second)).await;

    end_guest(&door.registry, &door.tokens, &guest)?;
    let bearer = who.bearer.as_ref().ok_or("no bearer")?;
    assert_eq!(bearer.standing(), Some(crate::auth::Standing::Revoked));
    for protocols in [first, format!("phux.v1, phux.bearer.{tab}")] {
        door.refuses(browser_request(door.addr, &protocols)).await;
    }
    Ok(())
}
