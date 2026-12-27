//! `--ensure` against a server this phux cannot speak to.

use std::os::unix::net::UnixListener;

use phux_client::testkit::{ScriptSpec, ScriptedServer};

use super::{Fixture, bounded_output};

/// A server of another protocol major is there, but no command of this phux
/// can use it, so a script must not go on.
#[test]
fn a_server_of_another_major_is_not_reported_as_ready() {
    let fixture = Fixture::line_one();
    let listener = UnixListener::bind(&fixture.socket).expect("bind");
    listener.set_nonblocking(true).expect("nonblocking");
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            let listener = tokio::net::UnixListener::from_std(listener).expect("listener");
            loop {
                let refusal = "incompatible protocol: client offered 1.4.0, server requires 2.x; \
                               update phux there";
                let spec = ScriptSpec::new().refuse_hello(
                    phux_protocol::wire::frame::ErrorCode::VersionIncompatible,
                    refusal,
                );
                ScriptedServer::accept(&listener, spec).await;
            }
        });
    });
    for json in [false, true] {
        let mut command = fixture.command();
        command.args(["server", "--ensure"]);
        if json {
            command.arg("--json");
        }
        let output = bounded_output(&mut command);
        let text = String::from_utf8_lossy(&output.stderr).into_owned()
            + &String::from_utf8_lossy(&output.stdout);
        assert_eq!(output.status.code(), Some(1), "{text}");
        assert!(text.contains("older than the server"), "{text}");
        assert!(text.contains("phux update"), "{text}");
        assert!(!text.contains("kill"), "{text}");
        assert!(!text.contains("\"running\":true"), "{text}");
    }
}
