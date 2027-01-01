//! A computer where a 2.0 server runs beside a 1.x one, two ports further.

use std::error::Error;
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::Child;
use std::time::Duration;

use bytes::BytesMut;
use phux_protocol::v2::client::{FromClient, Hello};

use super::*;

/// Over QUIC it hangs up before its refusal is out.
#[test]
fn over_quic_a_computer_that_runs_1x_is_to_be_updated() -> Result<(), Box<dyn Error>> {
    let far = Paired::at(Computer::old, |_| Ok("*@global".to_owned()))?;
    refuses_all(&has_box(&far, &format!("quic://{}", far.quic))?);
    ends_1x(far)
}

/// The one of 2.0 is two ports further, and nobody adds the computer again.
#[test]
fn a_2_0_server_beside_a_1x_one_is_reached() -> Result<(), Box<dyn Error>> {
    let (far, mut second) = beside_1x()?;
    for endpoint in endpoints(&far) {
        let near = has_box(&far, &endpoint)?;
        until("its door beside the other", || {
            let said = near.says(&["ls", "--remote", "box"]);
            said.out.contains("beside").then_some(())
        });
        assert!(near.does(&["ls", "box"]).contains("beside"), "{endpoint}");
        near.does(&["snapshot", "box/beside"]);
        near.does(&["doctor", "--remote", "box"]);
        // It gets as far as to look for the session there.
        near.at_a_terminal("attach", &["box/nothing"])
            .await_painted(&["phux ls box"], SOON);
    }
    far.here.stops()?;
    second.wait()?;
    ends_1x(far)
}

/// The 2.0 server waits some minutes before it takes the ports of one that ended.
/// Nobody is on them meanwhile.
#[test]
fn a_2_0_server_is_reached_as_soon_as_1x_has_ended() -> Result<(), Box<dyn Error>> {
    let (mut far, mut second) = beside_1x()?;
    let stands_in = || {
        let said = far.here.phux(&["status"]).ok()?;
        let both = said
            .out
            .matches("while that port is kept for phux 1.x")
            .count()
            == 2;
        both.then_some(())
    };
    until("its doors beside the others", stands_in);
    assert!(far.here.in_1x(&["kill", "--server"]).status()?.success());
    far.server.wait()?;
    for endpoint in endpoints(&far) {
        let near = has_box(&far, &endpoint)?;
        let listed = near.does(&["ls", "--remote", "box"]);
        assert!(listed.contains("beside"), "{endpoint}: {listed}");
        let (way, mut pipe) = pipes(&near)?;
        let mut app = Client::over(way);
        app.greet(Hello::new("a test"));
        drop(app);
        assert!(pipe.wait()?.success());
        let mut phone = Phone::new(far.target(&endpoint)?)?;
        phone.shows();
    }
    stands_in().ok_or("it had the ports already")?;
    until_within(Duration::from_secs(60), "that they are free", || {
        let said = far.here.phux(&["status"]).ok()?;
        let all = said
            .out
            .matches("it is free, and kept for three minutes")
            .count()
            == 2;
        all.then_some(())
    });
    far.here.stops()?;
    second.wait()?;
    Ok(())
}

/// The desktop app has its way there from `phux host-pipe`.
#[test]
fn a_pipe_reaches_a_2_0_server_beside_a_1x_one() -> Result<(), Box<dyn Error>> {
    let (far, mut second) = beside_1x()?;
    for endpoint in endpoints(&far) {
        let near = has_box(&far, &endpoint)?;
        until("its door beside the other", || {
            let said = near.says(&["ls", "--remote", "box"]);
            said.out.contains("beside").then_some(())
        });
        let (way, mut pipe) = pipes(&near)?;
        let mut app = Client::over(way);
        app.greet(Hello::new("a test"));
        let mut sessions = app.host_view().sessions.into_iter();
        assert!(
            sessions.any(|line| line.session.name == "beside"),
            "{endpoint}"
        );
        drop(app);
        assert!(pipe.wait()?.success());
    }
    far.here.stops()?;
    second.wait()?;
    ends_1x(far)
}

/// Over QUIC the refusal is not out before it hangs up, and the pipe says that.
#[test]
fn a_pipe_to_1x_alone_says_why_it_ends() -> Result<(), Box<dyn Error>> {
    let far = Paired::at(Computer::old, |_| Ok("*@global".to_owned()))?;
    let whys = [
        "lost attach loop io error: connection lost: ",
        "client offered 2.0.0, server requires 1.x; update the phux server",
    ];
    for (endpoint, why) in endpoints(&far).iter().zip(whys) {
        let near = has_box(&far, endpoint)?;
        let (mut way, mut pipe) = pipes(&near)?;
        let mut hello = BytesMut::new();
        FromClient::from(Hello::new("a test")).encode(&mut hello)?;
        way.write_all(&hello)?;
        let mut said = Vec::new();
        way.read_to_end(&mut said)?;
        let said = String::from_utf8_lossy(&said);
        assert!(said.contains(why), "{endpoint}: {said}");
        assert!(pipe.wait()?.success());
    }
    ends_1x(far)
}

/// A computer where 1.x has the usual ports and 2.0 those two further, with a
/// session `beside` in the 2.0 one.
fn beside_1x() -> Result<(Paired, Child), Box<dyn Error>> {
    let far = Paired::at(Computer::old, |_| Ok("*@global".to_owned()))?;
    let second = serves(&far.here, &far.here.socket(), far.quic, far.web)?;
    // Without it `phux new` would start one that has no ports.
    until("the 2.0 server", || {
        UnixStream::connect(far.here.socket()).ok()
    });
    far.here
        .does(&["new", "--json", "-s", "beside", "--", "/bin/cat"])?;
    Ok((far, second))
}

fn ends_1x(mut far: Paired) -> Result<(), Box<dyn Error>> {
    let mut stop = far.here.in_1x(&["kill", "--server"]);
    assert!(stop.status()?.success());
    far.server.wait()?;
    Ok(())
}

fn endpoints(far: &Paired) -> [String; 2] {
    [format!("quic://{}", far.quic), format!("wss://{}", far.web)]
}

/// One that has `far` as its `box`, at `endpoint`.
fn has_box(far: &Paired, endpoint: &str) -> std::io::Result<Any> {
    let near = Any::start(2);
    let config = near.home().join(".config/phux/config.toml");
    std::fs::create_dir_all(near.home().join(".config/phux"))?;
    std::fs::write(&config, "")?;
    dials(&config, "box", endpoint, &far.trust)?;
    Ok(near)
}

/// The way to `box` that `phux host-pipe` opened, and the pipe.
fn pipes(near: &Any) -> std::io::Result<(UnixStream, Child)> {
    let door = near.home().join("door");
    let listener = UnixListener::bind(&door)?;
    let mut pipe = near.command(&["host-pipe", "--", "box"]);
    let pipe = pipe.arg(&door).spawn()?;
    let (mut way, _) = listener.accept()?;
    let mut first = [0];
    way.read_exact(&mut first)?;
    assert_eq!(first, *b"\n", "the way is open");
    Ok((way, pipe))
}
