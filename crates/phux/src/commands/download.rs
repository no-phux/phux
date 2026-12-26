//! Thin headless download consumer: `GET_FILE` chunks into a local file.
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use phux_client::download::{DownloadOutcome, DownloadReceipt, DownloadRequest};

use super::json_err::{self, codes};

/// Run `phux download` as parsed.
pub(crate) fn run(
    args: crate::commands::DownloadArgs,
    socket: Option<std::path::PathBuf>,
) -> ExitCode {
    let start = Instant::now();
    let crate::commands::DownloadArgs {
        source,
        local,
        force,
        timeout,
        json,
        remote,
    } = args;
    let request = match request(&source, local, force, json) {
        Ok(request) => request,
        Err(code) => return code,
    };
    let deadline = start + timeout.get();
    let (rt, server, budget) = match remote.with_socket(socket).prepare_transfer(
        "download",
        json,
        deadline,
        "download deadline elapsed during server resolution; nothing written",
        |message| fail(json, message, 1),
    ) {
        Ok(prepared) => prepared,
        Err(code) => return code,
    };
    let status = rt.block_on(async {
        let deadline = tokio::time::Instant::now() + budget;
        let mut conn = match server.connect().await {
            Ok(conn) => conn,
            Err(err) => return server.report_unreachable(json, &err, "download"),
        };
        match phux_client::download::download_on(&mut conn, request, deadline).await {
            Ok(receipt) => print_receipt(&receipt, json),
            Err(err) => fail(json, &err.to_string(), 1),
        }
    });
    rt.shutdown_background();
    status
}

/// What to read and where to put it, or a refusal that needs no server.
pub(crate) fn request(
    source: &str,
    local: Option<PathBuf>,
    force: bool,
    json: bool,
) -> Result<DownloadRequest, ExitCode> {
    let (host, remote_path) = split_source(source);
    let path = Path::new(remote_path);
    let Some(file_name) = path.file_name().filter(|_| path.is_absolute()) else {
        return Err(fail(
            json,
            "SOURCE must be an absolute path to a file on the host, as PATH or HOST:PATH",
            2,
        ));
    };
    let mut local_path = local.unwrap_or_else(|| file_name.into());
    if local_path.is_dir() {
        local_path.push(file_name);
    }
    // The authoritative guard is the exclusive publish in the client helper;
    // this only saves a connection when the answer is already known.
    if local_path.exists() && !force {
        let exists = format!(
            "{} exists; pass --force to replace it",
            local_path.display()
        );
        return Err(fail(json, &exists, 2));
    }
    Ok(DownloadRequest {
        host: host.map(str::to_owned),
        remote_path: remote_path.to_owned(),
        local_path,
        force,
    })
}

/// `HOST:/abs/path` names a satellite of the connected server; a bare
/// absolute path reads the server itself. The split is only taken when the
/// prefix contains no `/`, so an absolute path is never mistaken for a host.
fn split_source(source: &str) -> (Option<&str>, &str) {
    match source.split_once(':') {
        Some((host, path)) if !host.is_empty() && !host.contains('/') && path.starts_with('/') => {
            (Some(host), path)
        }
        _ => (None, source),
    }
}

pub(crate) fn print_receipt(receipt: &DownloadReceipt, json: bool) -> ExitCode {
    let completed = receipt.outcome == DownloadOutcome::Completed;
    if json {
        outln!(
            "{}",
            serde_json::json!({"schema_version": 1, "receipt": receipt})
        );
    } else if completed {
        outln!("{}", receipt.local_path.display());
    }
    if completed {
        return ExitCode::SUCCESS;
    }
    if json {
        warn!("download refused: {}", receipt.message);
    } else {
        let (what, next) = refusal_words(
            &receipt.remote_path,
            receipt.host.as_deref(),
            &receipt.message,
        );
        error!("{what}");
        hint!("{next}");
    }
    ExitCode::FAILURE
}

/// A refused file read in words: what happened to `remote_path` (on
/// `host`), and what to do next. The server's own words `why` stay for
/// anything else. Shared by `phux download` and `phux cp`.
pub(crate) fn refusal_words(
    remote_path: &str,
    host: Option<&str>,
    why: &str,
) -> (String, &'static str) {
    let path = crate::output::quoted(remote_path);
    let on = host.map_or_else(String::new, |host| format!(" on {host}"));
    if why.contains("does not exist") {
        (
            format!("{path} doesn't exist{on}"),
            "check the path; it must be absolute",
        )
    } else if why.contains("not a regular file") {
        (
            format!("{path}{on} is not a regular file"),
            "name a regular file; folders and special files can't be downloaded",
        )
    } else if why.contains("not readable") {
        (
            format!("phux can't read {path}{on}"),
            "the server runs as another user; make the file readable to it",
        )
    } else {
        (
            format!("{path} wasn't downloaded: {why}"),
            "check the path and try again",
        )
    }
}

pub(crate) fn fail(json: bool, message: &str, status: u8) -> ExitCode {
    json_err::Refusal::new(
        codes::TRANSPORT,
        message,
        "check the source path, the local destination, and the server",
        status,
    )
    .emit(json)
}

#[cfg(test)]
mod tests {
    use super::{refusal_words, split_source};

    /// The server's words for a missing source read as a person's, for
    /// `phux download` and `phux cp` alike.
    #[test]
    fn a_missing_source_names_its_path_and_host() {
        let (what, next) = refusal_words(
            "/nope/file.txt",
            Some("fr-host"),
            "file download source does not exist",
        );
        assert_eq!(what, "'/nope/file.txt' doesn't exist on fr-host");
        assert_eq!(next, "check the path; it must be absolute");
        let (other, _) = refusal_words("/f", None, "disk on fire");
        assert_eq!(other, "'/f' wasn't downloaded: disk on fire");
    }

    #[test]
    fn a_host_prefix_is_taken_only_before_an_absolute_path() {
        assert_eq!(split_source("/a/b"), (None, "/a/b"));
        assert_eq!(split_source("mini:/a/b"), (Some("mini"), "/a/b"));
        assert_eq!(split_source("mini:relative"), (None, "mini:relative"));
        assert_eq!(split_source("/odd:dir/f"), (None, "/odd:dir/f"));
        assert_eq!(split_source(":/a"), (None, ":/a"));
    }
}
