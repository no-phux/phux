//! Gzipped tar fixtures: a release archive and a source archive.

use super::*;

/// A gzipped tar of `(name, type flag, link, data)`.
fn write_gz(members: &[(&str, u8, &str, &[u8])]) -> Vec<u8> {
    let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    let mut builder = ::tar::Builder::new(gz);
    for (name, flag, link, data) in members {
        let mut header = ::tar::Header::new_gnu();
        header.set_entry_type(::tar::EntryType::new(*flag));
        header.set_mode(0o644);
        header.set_size(if *flag == b'0' { data.len() as u64 } else { 0 });
        // `set_path` refuses `..`; the fixture wants to carry one.
        header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
        if !link.is_empty() {
            header.set_link_name(link).unwrap();
        }
        header.set_cksum();
        builder.append(&header, *data).unwrap();
    }
    builder.into_inner().unwrap().finish().unwrap()
}

pub(super) fn fixture(symlink: bool) -> Vec<u8> {
    let mut members = Vec::new();
    for name in ["tmd", "LICENSE", "THIRD_PARTY_NOTICES.md", "../ignored"] {
        let flag = if name == "tmd" && symlink { b'2' } else { b'0' };
        let link = if flag == b'2' { "/outside" } else { "" };
        members.push((name, flag, link, name.as_bytes()));
    }
    write_gz(&members)
}

pub(super) fn source_fixture() -> Vec<u8> {
    let names: Vec<String> = ["LICENSE", "THIRD_PARTY_NOTICES.md"]
        .iter()
        .map(|n| format!("tmd-{SOURCE_REV}/{n}"))
        .collect();
    write_gz(&[
        (&names[0], b'0', "", b"LICENSE"),
        (&names[1], b'0', "", b"THIRD_PARTY_NOTICES.md"),
    ])
}
