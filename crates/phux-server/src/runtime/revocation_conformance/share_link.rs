//! Share links (`docs/remote.md#sharing-a-session-read-only`) against the
//! real `paired` engine: a browser bearer that watches one session, sends
//! nothing, reaches nothing else, and ends live on revocation or expiry.

use std::path::PathBuf;
use std::sync::Arc;

use jiff::{SignedDuration, Timestamp};
use phux_protocol::ids::ResourceId as WireResourceId;
use phux_protocol::input::InputEvent;
use phux_protocol::input::paste::{PasteEvent, PasteTrust};
use phux_protocol::policy::{PeerIdentity, TransportType};
use phux_protocol::wire::frame::{
    AttachTarget, Command, CommandResult, CommandValue, DetachReason, ErrorCode, FrameKind,
    StateScope, ViewportInfo,
};

use super::{Connection, Fixture, acquire, local, settle};
use crate::auth::{BearerAdmission, ConnectionIdentity, ReloadingTokenStore};

type Outcome = Result<(), Box<dyn std::error::Error>>;

/// A `paired` server with sessions `alpha` and `beta`, and a share link to
/// `alpha` minted into its own token store.
struct Shared {
    fx: Fixture,
    _dir: tempfile::TempDir,
    tokens: PathBuf,
    store: Arc<ReloadingTokenStore>,
    secret: Vec<u8>,
    id: String,
    beta_session: u32,
    beta: WireResourceId,
}

fn shared(ttl: SignedDuration) -> Result<Shared, Box<dyn std::error::Error>> {
    let fx = Fixture::paired(&["observe@global"]);
    let (beta_session, beta) = fx.state.with_mut(|s| {
        let (session, pane) = s.seed_session("beta");
        (
            s.idspace.intern_session(session).get(),
            s.idspace.intern_resource(pane),
        )
    });
    let key = fx
        .state
        .with(|s| {
            let alpha = s.sessions().find_by_name("alpha")?;
            crate::policy::GroupPoint::of(s, alpha)?.key
        })
        .ok_or("alpha has a key")?;
    let dir = tempfile::tempdir()?;
    let tokens = dir.path().join("remote-tokens");
    let minted = crate::auth::mint_share_link(&tokens, &key, Timestamp::now() + ttl)?;
    let store = Arc::new(ReloadingTokenStore::load(tokens.clone())?);
    Ok(Shared {
        fx,
        _dir: dir,
        tokens,
        store,
        secret: hex::decode(minted.secret())?,
        id: minted.id,
        beta_session,
        beta,
    })
}

impl Shared {
    /// The browser's identity as the WebSocket upgrade stamps it, over
    /// `transport`.
    fn identity(&self, transport: TransportType) -> Result<ConnectionIdentity, &'static str> {
        let credential = self
            .store
            .authenticate_browser_and_touch(&self.secret)
            .ok_or("the link authenticates")?;
        Ok(ConnectionIdentity {
            peer: PeerIdentity {
                uid: 0,
                mcp_host_key: Some(credential.id.clone()),
                ..crate::test_support::peer(transport)
            },
            bearer: Some(BearerAdmission::new(Arc::clone(&self.store), &credential)),
            credential: Some(credential),
            ssh_origin: None,
        })
    }

    /// The browser, attached to `alpha`.
    async fn viewer(&self) -> Result<Connection, &'static str> {
        let viewer = self.fx.connect(self.identity(TransportType::WebSocket)?);
        viewer.hello().await;
        viewer.attach(1).await;
        Ok(viewer)
    }
}

fn denied(result: &CommandResult) -> bool {
    matches!(
        result,
        CommandResult::Error {
            code: ErrorCode::PermissionDenied,
            ..
        }
    )
}

fn paste() -> InputEvent {
    InputEvent::Paste(PasteEvent {
        trust: PasteTrust::Trusted,
        data: b"rm -rf ~\r".to_vec(),
    })
}

/// The link attaches to its session as a viewer, and every way to type,
/// resize, kill, reach `beta`, forward a port or read a file is refused.
#[tokio::test(flavor = "current_thread")]
async fn a_share_link_watches_its_session_and_does_nothing_else() -> Outcome {
    local(async {
        let shared = shared(SignedDuration::from_hours(1))?;
        let alpha = shared.fx.alpha.clone();
        let viewer = shared.viewer().await?;
        assert!(
            shared
                .fx
                .state
                .with(|s| s.clients().is_viewer(viewer.client, &alpha)),
            "the attach is a VIEWER whatever the browser asked"
        );

        let refused = [
            Command::RouteInput {
                terminal_id: alpha.clone(),
                event: paste(),
            },
            acquire(&alpha),
            Command::KillResource {
                terminal_id: alpha.clone(),
                operation_id: None,
            },
            Command::attach_terminal(shared.beta.clone(), None),
            Command::GetScreen {
                terminal_id: shared.beta.clone(),
                request_scrollback: None,
                cells: false,
                format: 0,
            },
            Command::Forward {
                op: phux_protocol::forward::ForwardOp::Open {
                    addr: "127.0.0.1".to_owned(),
                    port: 22,
                },
            },
            Command::GetFile {
                host: None,
                path: "/etc/hosts".to_owned(),
                offset: 0,
                max_bytes: 64,
            },
        ];
        for (request_id, command) in (10..).zip(refused) {
            let what = format!("{command:?}");
            let result = viewer.command(request_id, command).await;
            assert!(denied(&result), "{what} answered {result:?}");
        }

        // Its inventory is `alpha` alone.
        let state = viewer
            .command(
                30,
                Command::GetState {
                    scope: StateScope::Server,
                },
            )
            .await;
        let CommandResult::OkWith(CommandValue::State(snapshot)) = state else {
            return Err(format!("GET_STATE answered {state:?}").into());
        };
        let names: Vec<_> = snapshot.sessions.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["alpha"]);

        // A frame-level attach to `beta` is refused (one uncorrelated
        // denial; the guard rate-limits them).
        viewer.send(&FrameKind::Attach {
            attach_id: 2,
            target: AttachTarget::ById(phux_protocol::ids::SessionId::new(shared.beta_session)),
            viewport: ViewportInfo::new(80, 24),
            request_scrollback: false,
            scrollback_limit_lines: 0,
            role_policy: None,
        });
        viewer
            .wait_for("the refused ATTACH", |frame| {
                matches!(
                    frame,
                    FrameKind::Error {
                        request_id: None,
                        code: ErrorCode::PermissionDenied,
                        ..
                    }
                )
            })
            .await;
        let attached = shared.fx.state.with(|s| {
            s.attached()
                .get(&viewer.client)
                .map(|client| client.session)
        });
        let alpha_session = shared.fx.state.with(|s| s.sessions().find_by_name("alpha"));
        assert_eq!(attached, alpha_session, "still on alpha");
        assert!(viewer.is_open(), "denials never close the view");
        Ok(())
    })
    .await
}

/// `phux pair revoke` ends a live view within one watcher sweep.
#[tokio::test(flavor = "current_thread")]
async fn revoking_a_share_link_ends_the_live_view() -> Outcome {
    local(async {
        let shared = shared(SignedDuration::from_hours(1))?;
        let viewer = shared.viewer().await?;
        crate::auth::revoke_credential(&shared.tokens, &shared.id)?;
        shared.fx.sweep();
        viewer
            .assert_ended_with(DetachReason::AuthorizationRevoked)
            .await;
        assert!(
            shared
                .store
                .authenticate_browser_and_touch(&shared.secret)
                .is_none(),
            "and no new browser gets in"
        );
        Ok(())
    })
    .await
}

/// A link past its expiry ends its live view and admits nobody new.
#[tokio::test(flavor = "current_thread")]
async fn an_expired_share_link_ends_the_live_view() -> Outcome {
    local(async {
        let shared = shared(SignedDuration::from_millis(1500))?;
        let viewer = shared.viewer().await?;
        tokio::time::sleep(std::time::Duration::from_millis(1600)).await;
        shared.fx.sweep();
        viewer
            .assert_ended_with(DetachReason::AuthorizationExpired)
            .await;
        assert!(
            shared
                .store
                .authenticate_browser_and_touch(&shared.secret)
                .is_none()
        );
        settle().await;
        Ok(())
    })
    .await
}

/// The `paired` engine mints a share link's grant only over a WebSocket.
#[tokio::test(flavor = "current_thread")]
async fn a_share_link_is_refused_on_any_other_transport() -> Outcome {
    local(async {
        let shared = shared(SignedDuration::from_hours(1))?;
        let engine = shared.fx.state.with(|s| s.config().policy_engine.clone());
        let quic = shared.identity(TransportType::Quic)?;
        assert!(
            engine
                .authorize_hello(&quic.peer, quic.credential.as_ref())
                .await
                .is_err()
        );
        let ws = shared.identity(TransportType::WebSocket)?;
        let grant = engine
            .authorize_hello(&ws.peer, ws.credential.as_ref())
            .await
            .map_err(|error| error.to_string())?;
        assert!(grant.is_view_only());
        Ok(())
    })
    .await
}
