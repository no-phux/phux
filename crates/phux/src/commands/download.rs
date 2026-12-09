//! Thin headless download consumer: `GET_FILE` chunks into a local file.
use std::path::Path;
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
    let (host, remote_path) = split_source(&source);
    let path = Path::new(remote_path);
    let Some(file_name) = path.file_name().filter(|_| path.is_absolute()) else {
        return fail(
            json,
            "SOURCE must be an absolute path to a file on the host, as PATH or HOST:PATH",
            2,
        );
    };
    let mut local_path = local.unwrap_or_else(|| file_name.into());
    if local_path.is_dir() {
        local_path.push(file_name);
    }
    // The authoritative guard is the exclusive publish in the client helper;
    // this only saves a connection when the answer is already known.
    if local_path.exists() && !force {
        return fail(
            json,
            &format!(
                "{} exists; pass --force to replace it",
                local_path.display()
            ),
            2,
        );
    }
    let request = DownloadRequest {
        host: host.map(str::to_owned),
        remote_path: remote_path.to_owned(),
        local_path,
        force,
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

fn print_receipt(receipt: &DownloadReceipt, json: bool) -> ExitCode {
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
        let (what, next) = refusal_words(receipt);
        error!("{what}");
        hint!("{next}");
    }
    ExitCode::FAILURE
}

/// A refused download in words: what happened to which file, and what to
/// do next. The server's own words stay for anything else.
fn refusal_words(receipt: &DownloadReceipt) -> (String, &'static str) {
    let path = crate::output::quoted(&receipt.remote_path);
    let on = receipt
        .host
        .as_deref()
        .map_or_else(String::new, |host| format!(" on {host}"));
    let why = receipt.message.as_str();
    if why.contains("does not exist") {
        (
            format!("{path} doesn't exist{on}"),
            "check the path; it must be absolute",
        )
    } else if why.contains("not a regular file") {
        (
            format!("{path}{on} isn't a file"),
            "name one file; a folder can't be downloaded",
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

fn fail(json: bool, message: &str, status: u8) -> ExitCode {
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
    use super::split_source;

    #[test]
    fn a_host_prefix_is_taken_only_before_an_absolute_path() {
        assert_eq!(split_source("/a/b"), (None, "/a/b"));
        assert_eq!(split_source("mini:/a/b"), (Some("mini"), "/a/b"));
        assert_eq!(split_source("mini:relative"), (None, "mini:relative"));
        assert_eq!(split_source("/odd:dir/f"), (None, "/odd:dir/f"));
        assert_eq!(split_source(":/a"), (None, ":/a"));
    }
}
