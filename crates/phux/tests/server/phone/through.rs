//! What a device may do on a computer that is linked to the one that it was
//! paired with: no more than here, and only as long as it is paired here.

use std::path::Path;

use phux_client::blocks::{News, Once, State, same};
use phux_client_core::blocks::Request;
use phux_core::block::CloseTarget;
use phux_protocol::v2::OperationId;

use super::{PHONE, Paired, Phone, Tested};
use crate::box_there::{Any, stands_in};
use crate::line::Computer;

/// One that may do `scope` on everything, and a computer linked to its own.
fn linked(scope: &str) -> Result<(Paired, Any), Box<dyn std::error::Error>> {
    linked_to(scope, |_| vec!["/bin/cat".to_owned()])
}

/// The same with another program there, which gets the home of this one.
pub(super) fn linked_to(
    scope: &str,
    program: impl Fn(&Path) -> Vec<String>,
) -> Result<(Paired, Any), Box<dyn std::error::Error>> {
    let paired = Paired::at(Computer::socket, |_| Ok(scope.to_owned()))?;
    let far = Any::start(2);
    let home = paired.here.home.path();
    let program = program(home);
    let program = program.iter().map(String::as_str);
    let new = ["new", "--json", "-s", "work", "--"].into_iter();
    far.does(&new.chain(program).collect::<Vec<_>>());
    stands_in(home, &far.command(&[]));
    let config = home.join(".config/phux/config.toml");
    let known = std::fs::read_to_string(&config)?;
    let link = "[[satellites]]\nname = \"box\"\nendpoint = \"ssh://box\"\n";
    std::fs::write(&config, format!("{known}\n{link}"))?;
    Ok((paired, far))
}

/// What became of it there.
fn became(phone: &mut Phone, asked: OperationId) -> String {
    phone.hears("what became of it", |news| match news {
        News::Became { operation, how } if *operation == asked => Some(format!("{how:?}")),
        _ => None,
    })
}

#[test]
fn who_only_looks_here_only_looks_there() -> Tested {
    let (mut paired, far) = linked("inventory,observe@global")?;
    for (scheme, at) in [("quic", paired.quic), ("wss", paired.web)] {
        let target = paired.target(&format!("{scheme}://{at}"))?;
        let mut there = Phone::new(target.behind("box".to_owned()))?;
        let session = there.shows();
        let block = there.opens(session)?;
        let close = Request::close(CloseTarget::Block(same(&block.of.block)?), 0);
        let mut asked = there.types(block, scheme);
        asked.push(there.computer.once(Once::Change(close)));
        for one in asked {
            let how = became(&mut there, one);
            assert!(!how.starts_with("Done"), "{how}");
        }
        assert!(!far.does(&["snapshot", "@1"]).contains(scheme));
    }
    paired.here.stops()?;
    paired.server.wait()?;
    Ok(())
}

/// It hears why, as it does here, and does not go on trying.
#[test]
fn who_is_removed_here_is_out_there_too() -> Tested {
    for scheme in ["quic", "wss"] {
        let (mut paired, far) = linked(PHONE)?;
        let at = match scheme {
            "quic" => paired.quic,
            _ => paired.web,
        };
        let target = paired.target(&format!("{scheme}://{at}"))?;
        let mut there = Phone::new(target.behind("box".to_owned()))?;
        let session = there.shows();
        let block = there.opens(session)?;
        let keys = there.types(block, "before");
        there.are_done(keys);
        paired.here.does(&["workload", "revoke", &paired.device])?;
        let refused = there.is("a refusal", |state| matches!(state, State::Refused(_)));
        let State::Refused(why) = refused else {
            return Err("not refused".into());
        };
        // A WebSocket has no words for it, only the status.
        assert!(why.contains("pair") || why.contains("401"), "{why}");
        there.types(block, "after");
        let shown = far.does(&["snapshot", "@1"]);
        assert!(shown.contains("before"), "{shown}");
        assert!(!shown.contains("after"), "{shown}");
        paired.here.stops()?;
        paired.server.wait()?;
    }
    Ok(())
}
