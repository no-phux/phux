//! `phux host add` and `phux host renew`: this computer gets a certificate of
//! its own on another one, and a new one in time.

use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::net::UdpSocket;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Child;

use serde_json::Value;

use crate::cli::Said;
use crate::line::Computer;
use crate::paired;
use crate::server::{built, until};

type Tested<T = ()> = Result<T, Box<dyn Error>>;

/// Two computers of which `near` was given `far` as `box`.
struct Enrolled {
    near: Computer,
    far: Computer,
    server: Child,
    add: Vec<String>,
}

/// It runs phux on the other computer and keeps what went there. While the
/// file `spoils` is there, the certificate that comes back is none. When a new
/// key is to take its place, `cut` lets nothing through, and `lost` loses the
/// first answer.
fn ssh(near: &Computer, far: &Computer) -> Tested {
    let mut env = String::new();
    for (name, value) in far.command(&[]).get_envs() {
        let name = name.to_str().ok_or("no text")?;
        let value = value.unwrap_or_default().to_str().ok_or("no text")?;
        write!(env, " {name}='{value}'")?;
    }
    let (home, phux) = (near.home.path().display(), PathBuf::from(built("phux")));
    let programs = phux.parent().ok_or("no folder")?.display();
    let text = format!(
        "#!/bin/sh\ncd '{home}'\n[ \"$1\" = -G ] && {{ echo 'hostname 127.0.0.1'; exit; }}\n\
         while :; do case \"$1\" in -[Fiop]) shift 2;; -*) shift;; *) break;; esac; done\nshift\n\
         echo \"$*\" >> calls\n\
         runs() {{ env -i{env} PATH='{programs}:/usr/bin:/bin' /bin/sh -c \"$*\"; }}\nspoil=cat\n\
         [ -f spoils ] && spoil='sed s/BEGIN.CERTIFICATE/BEGIN_PRIVATE_KEY/'\n\
         case \"$*\" in *'workload add-key'*) tee -a sent | runs \"$@\" | $spoil;;\n\
         *'workload renew'*) cat > asked; cat asked >> sent\n\
         if grep -q 'BEGIN CERTIFICATE-' asked; then [ -f cut ] && exit 255\n\
         [ -f lost ] && {{ rm lost; runs \"$@\" < asked > answer; exit 255; }}; fi\n\
         runs \"$@\" < asked > answer; code=$?; $spoil < answer; exit $code;;\n\
         *) runs \"$@\";; esac\n"
    );
    let path = near.home.path().join("ssh");
    fs::write(&path, text)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

impl Enrolled {
    fn new() -> Tested<Self> {
        let (near, far) = (Computer::new()?, Computer::new()?);
        paired::write_paired_policy(&far.home.path().join(".config/phux/config.toml"));
        ssh(&near, &far)?;
        let port = UdpSocket::bind("127.0.0.1:0")?.local_addr()?.port();
        // On every address, as a computer that is really elsewhere.
        let server = far.starts(&["--session", "work", "--quic", &format!("0.0.0.0:{port}")])?;
        until("its port", || {
            let status = far.phux(&["status", "--json"]).ok()?.json();
            status["remote_listeners"][0]["bound"]
                .as_bool()?
                .then_some(())
        });
        let at = format!("127.0.0.1:{port}");
        let add = ["host", "add", "me@127.0.0.1", "--name", "box", "--endpoint"];
        let add = [&add[..], &[&at, "--no-service", "--json"]].concat();
        let add = add.into_iter().map(str::to_owned).collect();
        Ok(Self {
            near,
            far,
            server,
            add,
        })
    }

    fn phux(&self, args: &[&str]) -> Tested<Said> {
        self.phux_with(&[], args)
    }

    fn phux_with(&self, env: &[(&str, &Path)], args: &[&str]) -> Tested<Said> {
        let mut command = self.near.command(args);
        let output = command
            .envs(env.iter().copied())
            .env("PHUX_SSH", self.near.home.path().join("ssh"))
            .output()?;
        Ok(Said {
            code: output.status.code(),
            out: String::from_utf8(output.stdout)?,
            err: String::from_utf8(output.stderr)?,
        })
    }

    /// Add it, and give what is said of the certificate.
    fn adds(&self) -> Tested<Value> {
        let args: Vec<_> = self.add.iter().map(String::as_str).collect();
        let said = self.phux(&args)?;
        let added = said.json()["enrollment"].take();
        let endpoint = self.entry()?["endpoint"].clone();
        let endpoint = endpoint.as_str().unwrap_or_default();
        assert!(endpoint.starts_with("quic://"), "{said:?}");
        Ok(added)
    }

    /// What the config here has for it.
    fn entry(&self) -> Tested<toml::Value> {
        let config = self.near.home.path().join(".config/phux/config.toml");
        let config: toml::Value = toml::from_str(&fs::read_to_string(config)?)?;
        let mut all = config["remote"].as_array().ok_or("no list")?.iter();
        let one = all.find(|entry| entry["name"].as_str() == Some("box"));
        Ok(one.ok_or("no entry")?.clone())
    }

    fn path(&self, key: &str) -> Tested<PathBuf> {
        Ok(self.entry()?[key].as_str().ok_or("no path")?.into())
    }

    /// Whom the other computer takes this one for.
    fn is(&self) -> Tested<Value> {
        let said = self.phux(&["whoami", "--remote", "box", "--json"])?;
        Ok(said.json()["credential_id"].take())
    }

    /// Those that the other computer lets in, or let in.
    fn known(&self, status: &str) -> Tested<Vec<Value>> {
        let listed = self.far.phux(&["workload", "list", "--json"])?.json();
        let all = listed["credentials"].as_array().ok_or("no list")?;
        let all = all.iter().filter(|one| one["status"] == status);
        Ok(all.map(|one| one["credential_id"].clone()).collect())
    }

    /// What the other computer has of it.
    fn record(&self, id: &Value) -> Tested<Value> {
        let listed = self.far.phux(&["workload", "list", "--json"])?.json();
        let mut all = listed["credentials"].as_array().ok_or("no list")?.iter();
        let one = all.find(|one| one["credential_id"] == *id);
        Ok(one.ok_or("no record")?.clone())
    }

    fn is_let_in_as(&self, id: &Value) -> Tested {
        assert_eq!(self.is()?, *id);
        assert_eq!(self.known("active")?, std::slice::from_ref(id));
        Ok(())
    }

    /// The new one is let in, and only after that the one before is not.
    fn went_on(&self, enrollment: &Value, before: &Value) -> Tested<Value> {
        assert_eq!(enrollment["status"], "enrolled", "{enrollment}");
        assert_eq!(enrollment["previous_credential_id"], *before);
        assert_eq!(enrollment["previous_revoked"], true);
        let now = enrollment["credential_id"].clone();
        assert_eq!(self.is()?, now);
        assert_eq!(self.known("active")?, std::slice::from_ref(&now));
        let calls = fs::read_to_string(self.near.home.path().join("calls"))?;
        let before = before.as_str().ok_or("no id")?;
        let given = calls
            .rfind("workload add-key")
            .ok_or("none was asked for")?;
        let taken = calls.rfind(&format!("workload revoke {before}"));
        assert!(taken.ok_or("it was not taken back")? > given, "{calls}");
        Ok(now)
    }

    /// The way that was saved does not work any more, so it is made again.
    fn loses(&self, key: &str) -> Tested {
        Ok(fs::remove_file(self.path(key)?)?)
    }

    fn ends(mut self) -> Tested {
        self.far.stops()?;
        self.server.wait()?;
        Ok(())
    }
}

#[test]
fn it_gets_a_certificate_and_its_key_stays_here() -> Tested {
    let both = Enrolled::new()?;
    let first = both.adds()?["credential_id"].clone();
    assert_eq!(both.is()?, first);
    let key = fs::read_to_string(both.path("client-key")?)?;
    for file in ["client-cert", "client-key"] {
        let mode = fs::metadata(both.path(file)?)?.permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "{file}");
    }
    let home = both.near.home.path();
    let sent = fs::read_to_string(home.join("sent"))?;
    assert!(sent.contains("CERTIFICATE REQUEST"));
    let said = sent + &fs::read_to_string(home.join("calls"))?;
    assert!(!said.contains("PRIVATE KEY"));
    let secret = key.lines().filter(|line| !line.starts_with('-'));
    assert_eq!(secret.filter(|line| said.contains(line)).count(), 0);

    // It is taken back there.
    let id = first.as_str().ok_or("no id")?;
    both.far.does(&["pair", "revoke", id])?;
    let refused = both.phux(&["whoami", "--remote", "box", "--json"])?;
    assert_ne!(refused.code, Some(0), "{refused:?}");
    both.ends()
}

#[test]
fn another_one_takes_its_place_once_it_works() -> Tested {
    let both = Enrolled::new()?;
    let first = both.adds()?["credential_id"].clone();
    let was = both.path("client-cert")?;

    // What comes back is of no use: the first one stays.
    let spoils = both.near.home.path().join("spoils");
    fs::write(&spoils, "")?;
    both.loses("token-file")?;
    let failed = both.adds()?;
    assert_eq!(failed["status"], "failed", "{failed}");
    assert_eq!(failed["credential_id"], first);
    assert_eq!(both.path("client-cert")?, was);
    assert_eq!(both.known("active")?, std::slice::from_ref(&first));
    assert_eq!(both.known("revoked")?.len(), 1);
    assert_eq!(both.is()?, first);
    fs::remove_file(spoils)?;

    both.loses("token-file")?;
    let second = both.went_on(&both.adds()?, &first)?;
    assert!(!was.exists());

    both.is_let_in_as(&second)?;
    both.ends()
}

/// The only right of [`narrow`].
const LESS: &str = "inventory,observe@host";

/// Two computers of which one may do less than everything on the other.
fn narrow() -> Tested<(Enrolled, Value)> {
    let both = Enrolled::new()?;
    let first = both.adds()?["credential_id"].clone();
    let id = first.as_str().ok_or("no id")?;
    let all = both.record(&first)?["scopes"].clone();
    both.far.does(&["workload", "grant", id, LESS])?;
    for scope in all.as_array().ok_or("no scopes")? {
        let scope = scope.as_str().ok_or("no text")?;
        both.far.does(&["workload", "ungrant", id, scope])?;
    }
    assert_eq!(both.record(&first)?["scopes"], serde_json::json!([LESS]));
    Ok((both, first))
}

/// Whoever has less than everything gets no more by asking for a new key, and
/// is still one entry there.
#[test]
fn a_new_key_may_do_what_the_old_one_might() -> Tested {
    let (both, first) = narrow()?;
    let (was, before) = (both.record(&first)?, both.entry()?);
    let mut last = first;
    for _ in 0..2 {
        let old = both.path("client-cert")?;
        let renewed = both.phux(&["host", "renew", "box", "--json"])?.json();
        let enrollment = &renewed["enrollment"];
        assert_eq!(enrollment["status"], "enrolled", "{enrollment}");
        assert_eq!(enrollment["previous_credential_id"], last);
        assert_eq!(enrollment["previous_revoked"], true);
        assert!(!old.exists());
        last = enrollment["credential_id"].clone();
        both.is_let_in_as(&last)?;
        let now = both.record(&last)?;
        for key in ["scopes", "principal", "subject", "status"] {
            assert_eq!(now[key], was[key], "{key}");
        }
        assert_eq!(both.known("revoked")?, [] as [Value; 0]);
    }
    let after = both.entry()?;
    for key in ["endpoint", "token-file", "cert-fingerprint", "ssh"] {
        assert_eq!(before.get(key), after.get(key), "{key}");
    }
    let missing = both.phux(&["host", "renew", "nosuch", "--json"])?;
    assert_ne!(missing.code, Some(0));
    both.ends()
}

/// What goes wrong on the way leaves everything as it was, and an answer that
/// is lost is asked for once more.
#[test]
fn a_renewal_that_fails_changes_nothing() -> Tested {
    let (both, first) = narrow()?;
    let (home, before) = (both.near.home.path(), both.entry()?);
    for wrong in ["spoils", "cut"] {
        fs::write(home.join(wrong), "")?;
        let failed = both.phux(&["host", "renew", "box", "--json"])?;
        assert_ne!(failed.code, Some(0), "{wrong}: {failed:?}");
        fs::remove_file(home.join(wrong))?;
        assert_eq!(both.entry()?, before, "{wrong}");
        both.is_let_in_as(&first)?;
    }
    fs::write(home.join("lost"), "")?;
    let renewed = both.phux(&["host", "renew", "box", "--json"])?.json();
    assert!(!home.join("lost").exists());
    both.is_let_in_as(&renewed["enrollment"]["credential_id"])?;
    both.ends()
}

/// One revocation ends it however often it was renewed, and there is nothing
/// left to renew.
#[test]
fn a_renewed_key_is_revoked_like_any_other() -> Tested {
    let (both, _) = narrow()?;
    let renewed = both.phux(&["host", "renew", "box", "--json"])?.json();
    let id = &renewed["enrollment"]["credential_id"];
    both.far
        .does(&["pair", "revoke", id.as_str().ok_or("no id")?])?;
    assert_eq!(both.known("active")?, [] as [Value; 0]);
    let add = "phux host add me@127.0.0.1 --name box";
    let refused = both.phux(&["ls", "--remote", "box"])?;
    assert!(refused.err.contains(add), "{refused:?}");
    let refused = both.phux(&["host", "renew", "box"])?;
    assert_ne!(refused.code, Some(0), "{refused:?}");
    assert!(refused.err.contains("was revoked"), "{refused:?}");
    assert!(refused.err.contains(add), "{refused:?}");
    both.ends()
}

/// An entry without one is shown that of the environment, when it is tried and
/// when it is used.
#[test]
fn the_one_of_the_environment_is_shown() -> Tested {
    let both = Enrolled::new()?;
    let first = both.adds()?["credential_id"].clone();
    let (cert, key) = (both.path("client-cert")?, both.path("client-key")?);
    let config = both.near.home.path().join(".config/phux/config.toml");
    let text = fs::read_to_string(&config)?;
    let bare = text.lines().filter(|line| !line.starts_with("client-"));
    fs::write(&config, bare.collect::<Vec<_>>().join("\n"))?;
    let whoami = ["whoami", "--remote", "box", "--json"];
    let (cert, key) = (("PHUX_WORKLOAD_CERT", &*cert), ("PHUX_WORKLOAD_KEY", &*key));
    let said = both.phux_with(&[cert, key], &whoami)?;
    assert_eq!(said.json()["credential_id"], first);
    assert_eq!(both.phux(&whoami)?.code, Some(1));

    // No new one comes, so only that one opens the direct way.
    fs::write(both.near.home.path().join("spoils"), "")?;
    let add: Vec<_> = both.add.iter().map(String::as_str).collect();
    for (env, way) in [(&[][..], "ssh://"), (&[cert, key], "quic://")] {
        let said = both.phux_with(env, &add)?;
        let endpoint = both.entry()?["endpoint"].clone();
        let endpoint = endpoint.as_str().ok_or("no text")?;
        assert!(endpoint.starts_with(way), "{endpoint} {said:?}");
    }
    both.ends()
}

/// One that lost half of what it had is found by the other half.
#[test]
fn half_of_it_is_enough_to_take_it_back() -> Tested {
    let both = Enrolled::new()?;
    let mut now = both.adds()?["credential_id"].clone();
    let config = both.near.home.path().join(".config/phux/config.toml");
    for lost in ["client-key", "client-cert"] {
        let files = [both.path("client-cert")?, both.path("client-key")?];
        let text = fs::read_to_string(&config)?;
        let kept = text.lines().filter(|line| !line.starts_with(lost));
        fs::write(&config, kept.collect::<Vec<_>>().join("\n"))?;
        now = both.went_on(&both.adds()?, &now)?;
        assert!(!files.iter().any(|file| file.exists()), "{lost}");
    }
    both.ends()
}

/// Whoever is asked by the same name has another authority by now.
#[test]
fn another_computer_of_that_name_gets_no_trust() -> Tested {
    let both = Enrolled::new()?;
    let first = both.adds()?["credential_id"].clone();
    let state = both.far.home.path().join("state/phux-dev");
    for file in ["workload-ca.pem", "workload-ca.key"] {
        fs::remove_file(state.join(file))?;
    }
    both.far.does(&["workload", "authority", "--init"])?;
    let before = both.entry()?;
    let refused = both.phux(&["host", "renew", "box", "--json"])?;
    assert_ne!(refused.code, Some(0), "{refused:?}");
    let why = "different workload authority";
    assert!(refused.err.contains(why), "{refused:?}");
    assert_eq!(both.entry()?, before);
    assert_eq!(both.known("active")?, [first]);
    both.ends()
}

/// It is said while it still works.
#[test]
fn one_that_is_over_soon_is_renewed() -> Tested {
    let both = Enrolled::new()?;
    let first = both.adds()?["credential_id"].clone();
    let far = &both.far;
    let scope = "inventory,observe,create,bind,input,signal@global";
    let short = paired::enroll(far.home.path(), "short", &[scope], |args, stdin| {
        let days = ["--expires-in", "432000"];
        let more = if args.contains(&"add-key") {
            &days[..]
        } else {
            &[]
        };
        paired::output_with_stdin(far.command(&[args, more].concat()), stdin)
    });
    fs::copy(&short.cert, both.path("client-cert")?)?;
    fs::copy(&short.key, both.path("client-key")?)?;
    far.does(&["workload", "revoke", first.as_str().ok_or("no id")?])?;

    let said = both.phux(&["whoami", "--remote", "box", "--json"])?;
    assert_eq!(said.json()["credential_id"], *short.credential_id);
    let doctor = both.phux(&["doctor", "--json"])?;
    for told in [&said.err, &doctor.out] {
        assert!(told.contains("phux host renew box"), "{told}");
    }
    both.went_on(&both.adds()?, &short.credential_id.into())?;
    let said = both.phux(&["whoami", "--remote", "box", "--json"])?;
    assert_eq!(said.err, "");
    both.ends()
}
