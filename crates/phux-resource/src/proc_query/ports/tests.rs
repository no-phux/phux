use std::net::IpAddr;

use phux_core::process::PortFamily;

use super::listening_ports;
use super::proc_net::{ListenRow, listen_rows, socket_inode};
use super::sock_diag::{Batch, read_batch, request};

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

/// One netlink message of `kind` around `payload`, padded to 4 bytes.
fn netlink(kind: u16, payload: &[u8]) -> Vec<u8> {
    let length = u32::try_from(16 + payload.len()).expect("length");
    let mut message = length.to_ne_bytes().to_vec();
    message.extend_from_slice(&kind.to_ne_bytes());
    message.extend_from_slice(&[0; 10]);
    message.extend_from_slice(payload);
    message.resize(message.len().next_multiple_of(4), 0);
    message
}

/// An `inet_diag_msg` for a socket of family `af` in `state`.
fn diag(af: u8, state: u8, port: u16, source: [u8; 16], inode: u32) -> Vec<u8> {
    let mut payload = vec![af, state, 0, 0];
    payload.extend_from_slice(&port.to_be_bytes());
    payload.extend_from_slice(&[0; 2]);
    payload.extend_from_slice(&source);
    payload.extend_from_slice(&[0; 44]);
    payload.extend_from_slice(&inode.to_ne_bytes());
    payload
}

#[test]
fn a_sock_diag_dump_yields_its_listeners_until_done() {
    let request = request(PortFamily::Ipv6);
    assert_eq!(request.len(), 72, "nlmsghdr + inet_diag_req_v2");
    assert_eq!(&request[16..18], &[10, 6], "AF_INET6, IPPROTO_TCP");
    assert_eq!(&request[20..24], &(1_u32 << 10).to_ne_bytes(), "LISTEN");

    let mut loopback = [0_u8; 16];
    loopback[..4].copy_from_slice(&[127, 0, 0, 1]);
    let mut datagram = netlink(20, &diag(2, 10, 5173, loopback, 31337));
    // An established socket the filter let through is still not a listener.
    datagram.extend(netlink(20, &diag(2, 1, 5174, loopback, 31338)));
    let mut rows = Vec::new();
    assert_eq!(
        read_batch(&datagram, PortFamily::Ipv4, &mut rows),
        Some(Batch::More)
    );
    assert_eq!(rows, vec![row(31337, "127.0.0.1", 5173)]);
    assert_eq!(
        read_batch(&netlink(3, &[0; 4]), PortFamily::Ipv4, &mut rows),
        Some(Batch::Done)
    );
    assert_eq!(
        read_batch(&netlink(2, &[0; 20]), PortFamily::Ipv4, &mut rows),
        None
    );
    assert_eq!(
        read_batch(&[1, 2, 3], PortFamily::Ipv4, &mut rows),
        None,
        "truncated"
    );

    let mut v6 = [0_u8; 16];
    v6[15] = 1;
    let mut rows = Vec::new();
    read_batch(
        &netlink(20, &diag(10, 10, 8080, v6, 7)),
        PortFamily::Ipv6,
        &mut rows,
    );
    assert_eq!(rows, vec![row(7, "::1", 8080)]);
}

/// Netlink and the `/proc` tables agree about a listener this process holds.
#[cfg(target_os = "linux")]
#[test]
fn sock_diag_and_the_proc_tables_name_the_same_listener() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let me = i32::try_from(std::process::id()).expect("pid");
    let (diag, tables) = super::linux::sources(me);
    for rows in [
        diag.expect("sock_diag answers"),
        tables.expect("tables answer"),
    ] {
        assert!(
            rows.iter()
                .any(|row| row.port == port && row.address.is_loopback()),
            "{port} in {rows:?}"
        );
    }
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
