use std::net::IpAddr;

use phux_core::process::PortFamily;

use super::listening_ports;
use super::proc_net::{ListenRow, listen_rows, socket_inode};

/// `/proc/net/tcp` from a little-endian host: a loopback dev server, an
/// all-interfaces one, an established connection, and a `TIME_WAIT` row.
const TCP: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:1435 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 31337 1 0000000000000000 100 0 0 10 0
   1: 00000000:0BB8 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 41000 1 0000000000000000 100 0 0 10 0
   2: 0100007F:1435 0100007F:D2F0 01 00000000:00000000 00:00000000 00000000  1000        0 41001 1 0000000000000000 20 4 30 10 -1
   3: 0100007F:9C40 0100007F:1435 06 00000000:00000000 03:00000F1E 00000000     0        0 0 3 0000000000000000
";

/// `/proc/net/tcp6`: `[::]:3000`, `[::1]:8080`, and a v4-mapped
/// `[::ffff:127.0.0.1]:8888`.
const TCP6: &str = "  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 00000000000000000000000000000000:0BB8 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 41002 1 0000000000000000 100 0 0 10 0
   1: 00000000000000000000000001000000:1F90 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 41003 1 0000000000000000 100 0 0 10 0
   2: 0000000000000000FFFF00000100007F:22B8 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 41004 1 0000000000000000 100 0 0 10 0
";

fn row(inode: u64, address: &str, port: u16) -> ListenRow {
    let address = address.parse::<IpAddr>().expect("address");
    let family = if address.is_ipv4() {
        PortFamily::Ipv4
    } else {
        PortFamily::Ipv6
    };
    ListenRow {
        inode,
        family,
        address,
        port,
    }
}

#[cfg(target_endian = "little")]
#[test]
fn only_listening_rows_are_read_with_their_inodes_and_addresses() {
    assert_eq!(
        listen_rows(TCP, PortFamily::Ipv4),
        vec![row(31337, "127.0.0.1", 5173), row(41000, "0.0.0.0", 3000)]
    );
    assert_eq!(
        listen_rows(TCP6, PortFamily::Ipv6),
        vec![
            row(41002, "::", 3000),
            row(41003, "::1", 8080),
            row(41004, "::ffff:127.0.0.1", 8888),
        ]
    );
}

#[test]
fn malformed_rows_are_skipped_not_guessed() {
    let rows = [
        "",
        "   0: 0100007F 00000000:0000 0A 0:0 0:0 0 1000 0 7 1",
        "   0: 0100007F:XYZ0 00000000:0000 0A 0:0 0:0 0 1000 0 7 1",
        "   0: 7F:1435 00000000:0000 0A 0:0 0:0 0 1000 0 7 1",
        "   0: 0100007F:1435 00000000:0000 0A 0:0 0:0 0 1000 0 notanumber 1",
        "   0: 0100007F:1435 00000000:0000 0A 0:0 0:0 0 1000",
    ]
    .join("\n");
    assert!(listen_rows(&rows, PortFamily::Ipv4).is_empty());
    // An IPv4-width address in the IPv6 table is no answer either.
    assert!(listen_rows(TCP, PortFamily::Ipv6).is_empty());
}

#[test]
fn only_socket_links_name_an_inode() {
    assert_eq!(socket_inode("socket:[31337]"), Some(31337));
    assert_eq!(socket_inode("pipe:[31337]"), None);
    assert_eq!(socket_inode("/dev/null"), None);
    assert_eq!(socket_inode("socket:[]"), None);
}

#[test]
fn impossible_roots_have_no_answer() {
    assert_eq!(listening_ports(0), None);
    assert_eq!(listening_ports(-1), None);
}

/// Set in the environment of the child [`listener_child`] runs as.
#[cfg(any(target_os = "linux", target_os = "macos"))]
const CHILD_ENV: &str = "PHUX_TEST_PORTS_LISTENER_CHILD";

/// Not a test of its own: the process the live test starts under a shell.
/// It binds loopback listeners, prints their ports, and holds them until
/// its stdin closes.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
#[ignore = "runs only as the live test's child"]
fn listener_child() {
    use std::io::{Read as _, Write as _};
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    let v4 = std::net::TcpListener::bind("127.0.0.1:0").expect("bind v4");
    let v6 = std::net::TcpListener::bind("[::1]:0").ok();
    let port = |listener: &std::net::TcpListener| listener.local_addr().expect("addr").port();
    let v6_port = v6.as_ref().map_or(0, port);
    let mut out = std::io::stdout();
    writeln!(out, "PORTS {} {v6_port}", port(&v4)).expect("report");
    out.flush().expect("flush");
    let _ = std::io::stdin().read_to_end(&mut Vec::new());
}

/// A listener two levels down a real process tree (a shell, then this
/// test binary) is seen with the pid that holds it, on both families, and
/// is gone once that process exits.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn a_listener_in_a_child_process_tree_is_seen() {
    use std::io::BufRead as _;
    use std::process::{Command, Stdio};

    let exe = std::env::current_exe().expect("test binary");
    // `; exit` keeps the shell from exec-ing into the child, so the
    // listener's holder is the shell's child, not the root itself.
    let mut shell = Command::new("/bin/sh")
        .args(["-c", "\"$0\" \"$@\"; exit $?"])
        .arg(exe)
        .args([
            "--exact",
            "proc_query::ports::tests::listener_child",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CHILD_ENV, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn shell");
    let root = i32::try_from(shell.id()).expect("pid");
    let stdout = shell.stdout.take().expect("stdout");
    // libtest may print the test's name ahead of it on the same line.
    let mut lines = std::io::BufReader::new(stdout)
        .lines()
        .map_while(Result::ok);
    let report = lines
        .by_ref()
        .find_map(|line| Some(line.split_once("PORTS ")?.1.to_owned()))
        .expect("the child reports its ports");
    let mut words = report.split_whitespace().map(str::parse::<u16>);
    let v4 = words.next().expect("v4").expect("v4 port");
    let v6 = words.next().expect("v6").expect("v6 port");

    let record = listening_ports(root).expect("the tree answers");
    let seen = |port: u16, family: PortFamily| {
        record
            .ports
            .iter()
            .find(|entry| entry.port == port && entry.family == family)
    };
    let held = seen(v4, PortFamily::Ipv4).unwrap_or_else(|| panic!("{v4} in {record:?}"));
    assert!(held.is_loopback(), "{held:?}");
    assert_ne!(held.pid, root, "the shell's child holds it");
    assert_eq!(
        crate::proc_query::process_parent(held.pid),
        Some(root),
        "{held:?}"
    );
    if v6 != 0 {
        let held6 = seen(v6, PortFamily::Ipv6).unwrap_or_else(|| panic!("{v6} in {record:?}"));
        assert_eq!(held6.address, "::1".parse::<IpAddr>().expect("::1"));
    }

    // Closing stdin ends the child; the shell exits after it.
    drop(shell.stdin.take());
    lines.for_each(drop);
    let status = shell.wait().expect("wait");
    assert!(status.success(), "{status:?}");
    assert_eq!(listening_ports(root), None, "a gone root has no answer");
}
