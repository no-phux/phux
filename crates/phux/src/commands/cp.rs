//! `phux cp`: copy one file between hosts by composing `GET_FILE` and `PUT_FILE`.
use std::process::ExitCode;

use phux_client::copy::CopyReceipt;

/// `HOST:/abs/path` names a satellite; a bare absolute path reads the server
/// itself. The split is only taken when the prefix contains no `/`.
pub(super) fn parse_source(source: &str) -> Result<(Option<String>, String), &'static str> {
    match split_host(source) {
        Some((host, path)) if path.starts_with('/') => Ok((Some(host), path.to_owned())),
        None if source.starts_with('/') => Ok((None, source.to_owned())),
        Some(_) | None => Err("SOURCE must be an absolute path, as PATH or HOST:PATH"),
    }
}

/// `HOST:` names the destination. The server chooses the path.
pub(super) fn parse_dest(dest: &str) -> Result<String, &'static str> {
    match split_host(dest) {
        Some((host, "")) => Ok(host),
        _ => Err("DEST must be HOST: with no path; the server chooses where the file lands"),
    }
}

fn split_host(spec: &str) -> Option<(String, &str)> {
    let (host, path) = spec.split_once(':')?;
    if host.is_empty() || host.contains('/') {
        return None;
    }
    Some((host.to_owned(), path))
}

pub(super) fn print_receipt(
    src: &str,
    dst_host: &str,
    receipt: &CopyReceipt,
    json: bool,
) -> ExitCode {
    if json {
        outln!(
            "{}",
            serde_json::json!({
                "src": src,
                "dst_host": dst_host,
                "dst_path": receipt.path,
                "bytes": receipt.bytes,
                "sha256": phux_client::copy::sha256_hex(&receipt.sha256),
            })
        );
    } else {
        outln!("{}", receipt.path);
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::{no_terminal, parse_dest, parse_source};

    #[test]
    fn source_and_dest_keep_an_absolute_path_on_its_host() {
        assert_eq!(
            parse_source("/etc/hostname").unwrap(),
            (None, "/etc/hostname".to_owned())
        );
        assert_eq!(
            parse_source("mini:/etc/hostname").unwrap(),
            (Some("mini".to_owned()), "/etc/hostname".to_owned())
        );
        assert!(parse_source("mini:relative").is_err());
        assert!(parse_source("relative").is_err());
        assert_eq!(parse_dest("box:").unwrap(), "box");
        assert!(parse_dest("box:/tmp/out").is_err());
        assert!(parse_dest("/tmp/out").is_err());
        assert_eq!(
            no_terminal("box"),
            "no live terminal on box; open one or pass --pane"
        );
    }
}
