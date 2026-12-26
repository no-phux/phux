//! Typed checkout methods (`Command::Checkout`) on the checkout the named
//! Terminal's child is in; a client never names a host path. Classified
//! `INPUT`: an input holder could already run `git` there. Git and `gh` run
//! on blocking workers under a global semaphore, with per-child deadlines and
//! output caps.

use phux_terminal_api::actor::TerminalResource as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use phux_git::Area as GitArea;
use phux_git::checkout::{self as git, Checkout, CheckoutError};
use phux_protocol::checkout::{
    CheckoutAnswer, CheckoutArea, CheckoutBranch, CheckoutBranches, CheckoutDiff, CheckoutEntry,
    CheckoutEntryKind, CheckoutFile, CheckoutRefusal, CheckoutRefusalCode, CheckoutRequest,
    CheckoutStatus, CheckoutTree, CheckoutTreeEntry, MAX_CHECKOUT_ANSWER_BYTES, encoded_answer_len,
};
use phux_protocol::ids::ResourceId as WireResourceId;
use phux_protocol::wire::frame::{CommandResult, CommandValue};
use tokio::sync::Semaphore;

use crate::resource::ResourceHandle;
use crate::state::SharedState;

mod wait;

/// Checkout operations running at once across every connection.
static CHECKOUT_WORKERS: Semaphore = Semaphore::const_new(8);
/// How long the Terminal actor has to report its working directory.
const CWD_DEADLINE: Duration = Duration::from_secs(2);
/// An outer bound past the children's own deadlines: a stage is one write
/// (30 s plus its `SIGTERM` grace) and then a full status read.
const WORK_DEADLINE: Duration = Duration::from_secs(90);

/// Answer one checkout request for a local Terminal.
pub(in crate::runtime) async fn handle(
    state: &SharedState,
    terminal_id: &WireResourceId,
    request: CheckoutRequest,
    contract: u8,
) -> CommandResult {
    let handle = state.with(|s| {
        s.idspace
            .resource_from_wire(terminal_id)
            .and_then(|core| s.resources().handle(core).cloned())
    });
    let Some(handle) = handle else {
        return crate::runtime::commands::terminal_not_found(terminal_id);
    };
    if let Err(error) = handle.terminal() {
        return crate::runtime::commands::wrong_resource_kind(error);
    }
    if let CheckoutRequest::Wait { seen, path } = request {
        let answer = wait::wait(&handle, &seen, path.map(PathBuf::from)).await;
        return CommandResult::OkWith(CommandValue::Checkout(Box::new(answer)));
    }
    let answer = match cwd(&handle).await {
        None => refused(
            CheckoutRefusalCode::CwdUnknown,
            "this terminal's working directory is not known",
        ),
        Some(cwd) => run_bounded(cwd, request).await,
    };
    CommandResult::OkWith(CommandValue::Checkout(Box::new(
        answer.for_contract(contract),
    )))
}

async fn cwd(handle: &ResourceHandle) -> Option<PathBuf> {
    tokio::time::timeout(
        CWD_DEADLINE,
        crate::runtime::apps::terminal::attach::query_pane_cwd(handle.clone()),
    )
    .await
    .ok()
    .flatten()
    .map(PathBuf::from)
}

async fn run_bounded(cwd: PathBuf, request: CheckoutRequest) -> CheckoutAnswer {
    let Ok(permit) = CHECKOUT_WORKERS.try_acquire() else {
        return refused(
            CheckoutRefusalCode::Busy,
            "too many checkout operations are running; retry",
        );
    };
    let work = tokio::task::spawn_blocking(move || {
        // Held until the blocking work returns, not until the wait ends.
        let _permit = permit;
        // Fitting serializes the answer, which can be megabytes: keep it on
        // the blocking worker too.
        fit(answer(&cwd, request))
    });
    match tokio::time::timeout(WORK_DEADLINE, work).await {
        Ok(Ok(answer)) => answer,
        Ok(Err(error)) => refused(
            CheckoutRefusalCode::Unknown,
            &format!("checkout worker failed: {error}"),
        ),
        Err(_) => refused(
            CheckoutRefusalCode::Timeout,
            "the checkout operation did not finish in time",
        ),
    }
}

/// Index writes run one at a time: two clients staging at once would
/// otherwise race for `index.lock` and one would fail spuriously. Reads take
/// no lock (`GIT_OPTIONAL_LOCKS=0`) and run beside them.
static INDEX_WRITES: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Run `request` against the checkout containing `cwd`. Blocking.
fn answer(cwd: &Path, request: CheckoutRequest) -> CheckoutAnswer {
    let _write = request.mutates().then(|| {
        INDEX_WRITES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    });
    let result = Checkout::open(cwd).and_then(|checkout| dispatch(&checkout, request));
    result.unwrap_or_else(|error| refusal(&error))
}

fn dispatch(
    checkout: &Checkout,
    request: CheckoutRequest,
) -> Result<CheckoutAnswer, CheckoutError> {
    Ok(match request {
        CheckoutRequest::Status => CheckoutAnswer::Status(status(checkout)?),
        CheckoutRequest::Diff { path, area } => {
            let git_area = git_area(area).ok_or_else(|| {
                CheckoutError::InvalidRequest(
                    "name the conflicted, staged, unstaged, or untracked area".to_owned(),
                )
            })?;
            let diff = checkout.diff(&path, git_area)?;
            CheckoutAnswer::Diff(CheckoutDiff {
                path,
                area,
                text: diff.text,
                truncated: diff.truncated,
                binary: diff.binary,
            })
        }
        CheckoutRequest::Log { skip, limit, path } => {
            CheckoutAnswer::Log(checkout.log(skip, limit, path.as_deref())?)
        }
        CheckoutRequest::Branches => CheckoutAnswer::Branches(branches(checkout.branches()?)),
        CheckoutRequest::Tree { dir } => {
            let listing = checkout.tree(&dir)?;
            CheckoutAnswer::Tree(tree(dir, listing))
        }
        CheckoutRequest::Read { path, max_bytes } => {
            let file = checkout.read(&path, max_bytes)?;
            CheckoutAnswer::File(CheckoutFile {
                path,
                size: file.size,
                binary: file.binary,
                truncated: file.truncated,
                text: file.text,
            })
        }
        CheckoutRequest::PullRequest => CheckoutAnswer::PullRequest(checkout.pull_request()?),
        CheckoutRequest::Stage { paths } => {
            checkout.stage(&paths)?;
            refreshed(checkout)
        }
        CheckoutRequest::Unstage { paths } => {
            checkout.unstage(&paths)?;
            refreshed(checkout)
        }
        CheckoutRequest::Show { sha } => CheckoutAnswer::Commit(checkout.show(&sha)?),
        CheckoutRequest::Wait { path, .. } => CheckoutAnswer::Stamp {
            stamp: git::stamp(Some(checkout.root()), path.as_deref().map(Path::new)),
        },
    })
}

/// The status after a write that landed; a failed read says so instead of
/// reading as a refused write.
fn refreshed(checkout: &Checkout) -> CheckoutAnswer {
    match status(checkout) {
        Ok(status) => CheckoutAnswer::Status(status),
        Err(error) => match refusal(&error) {
            CheckoutAnswer::Refused(refusal) => CheckoutAnswer::Applied(refusal),
            answer => answer,
        },
    }
}

fn status(checkout: &Checkout) -> Result<CheckoutStatus, CheckoutError> {
    let snapshot = checkout.status()?;
    Ok(CheckoutStatus {
        root: checkout.root().to_string_lossy().into_owned(),
        branch: snapshot.branch,
        head: snapshot.head,
        upstream: snapshot.upstream,
        ahead: snapshot.ahead,
        behind: snapshot.behind,
        entries: snapshot
            .changes
            .into_iter()
            .map(|change| CheckoutEntry {
                path: change.path,
                from: change.from,
                area: wire_area(change.area),
                code: change.code.to_string(),
                added: change.added,
                deleted: change.deleted,
                binary: change.binary,
            })
            .collect(),
        truncated: snapshot.truncated,
        total: count(snapshot.total),
    })
}

fn count(total: Option<usize>) -> Option<u32> {
    total.and_then(|total| u32::try_from(total).ok())
}

const fn git_area(area: CheckoutArea) -> Option<GitArea> {
    Some(match area {
        CheckoutArea::Conflicted => GitArea::Conflicted,
        CheckoutArea::Staged => GitArea::Staged,
        CheckoutArea::Unstaged => GitArea::Unstaged,
        CheckoutArea::Untracked => GitArea::Untracked,
        CheckoutArea::Unknown => return None,
    })
}

const fn wire_area(area: GitArea) -> CheckoutArea {
    match area {
        GitArea::Conflicted => CheckoutArea::Conflicted,
        GitArea::Staged => CheckoutArea::Staged,
        GitArea::Unstaged => CheckoutArea::Unstaged,
        GitArea::Untracked => CheckoutArea::Untracked,
    }
}

fn branches(list: git::BranchList) -> CheckoutBranches {
    CheckoutBranches {
        current: list.current,
        branches: list
            .branches
            .into_iter()
            .map(|branch| CheckoutBranch {
                name: branch.name,
                remote: branch.remote,
                current: branch.current,
                upstream: branch.upstream,
                ahead: branch.ahead,
                behind: branch.behind,
                sha: branch.sha,
                time: branch.time,
                subject: branch.subject,
            })
            .collect(),
        truncated: list.truncated,
        total: count(list.total),
    }
}

fn tree(dir: String, listing: git::Listing) -> CheckoutTree {
    CheckoutTree {
        dir,
        entries: listing
            .entries
            .into_iter()
            .map(|entry| CheckoutTreeEntry {
                name: entry.name,
                kind: match entry.kind {
                    git::EntryKind::File => CheckoutEntryKind::File,
                    git::EntryKind::Directory => CheckoutEntryKind::Directory,
                    git::EntryKind::Symlink => CheckoutEntryKind::Symlink,
                },
                size: entry.size,
                ignored: entry.ignored,
            })
            .collect(),
        truncated: listing.truncated,
        total: count(listing.total),
    }
}

fn refusal(error: &CheckoutError) -> CheckoutAnswer {
    let code = match error {
        CheckoutError::NotFound(_) => CheckoutRefusalCode::NotFound,
        CheckoutError::NotARepository => CheckoutRefusalCode::NotARepository,
        CheckoutError::InvalidPath(_) => CheckoutRefusalCode::InvalidPath,
        CheckoutError::InvalidRequest(_) => CheckoutRefusalCode::InvalidRequest,
        CheckoutError::Timeout => CheckoutRefusalCode::Timeout,
        CheckoutError::GitUnavailable => CheckoutRefusalCode::GitUnavailable,
        CheckoutError::Git(_) => CheckoutRefusalCode::GitFailed,
        CheckoutError::Io(_) => CheckoutRefusalCode::ReadFailed,
        CheckoutError::GhUnavailable => CheckoutRefusalCode::GhUnavailable,
        CheckoutError::GhUnauthenticated(_) => CheckoutRefusalCode::GhUnauthenticated,
        CheckoutError::NoPullRequest => CheckoutRefusalCode::NoPullRequest,
        CheckoutError::Gh(_) => CheckoutRefusalCode::GhFailed,
    };
    refused(code, &error.to_string())
}

fn refused(code: CheckoutRefusalCode, message: &str) -> CheckoutAnswer {
    CheckoutAnswer::Refused(CheckoutRefusal {
        code,
        message: message.to_owned(),
    })
}

/// Shrink `answer` until it encodes within [`MAX_CHECKOUT_ANSWER_BYTES`]:
/// JSON escaping can grow a 1 MiB text several times. Text halves at a line
/// boundary and lists halve, each flagged truncated.
fn fit(mut answer: CheckoutAnswer) -> CheckoutAnswer {
    for _ in 0..8 {
        if encoded_answer_len(&answer) <= MAX_CHECKOUT_ANSWER_BYTES {
            return answer;
        }
        shrink(&mut answer);
    }
    if encoded_answer_len(&answer) <= MAX_CHECKOUT_ANSWER_BYTES {
        answer
    } else {
        refused(
            CheckoutRefusalCode::InvalidRequest,
            "the answer is too large to send",
        )
    }
}

fn shrink(answer: &mut CheckoutAnswer) {
    match answer {
        CheckoutAnswer::Diff(diff) => {
            halve_text(&mut diff.text);
            diff.truncated = true;
        }
        CheckoutAnswer::File(file) => {
            halve_text(&mut file.text);
            file.truncated = true;
        }
        CheckoutAnswer::Status(status) => {
            halve(&mut status.entries);
            status.truncated = true;
        }
        CheckoutAnswer::Branches(list) => {
            halve(&mut list.branches);
            list.truncated = true;
        }
        CheckoutAnswer::Tree(tree) => {
            halve(&mut tree.entries);
            tree.truncated = true;
        }
        CheckoutAnswer::Log(log) => {
            halve(&mut log.commits);
            log.has_more = true;
        }
        CheckoutAnswer::PullRequest(pr) => halve(&mut pr.checks),
        CheckoutAnswer::Commit(detail) => {
            halve_text(&mut detail.diff);
            if detail.diff.is_empty() {
                halve(&mut detail.files);
                halve_text(&mut detail.message);
            }
            detail.truncated = true;
        }
        CheckoutAnswer::Refused(refusal) | CheckoutAnswer::Applied(refusal) => {
            halve_text(&mut refusal.message);
        }
        CheckoutAnswer::Stamp { .. } => {}
    }
}

fn halve<T>(items: &mut Vec<T>) {
    items.truncate(items.len() / 2);
}

/// Keep about half of `text`, ending at a line boundary when there is one.
fn halve_text(text: &mut String) {
    let mut cut = text.len() / 2;
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    let cut = text[..cut].rfind('\n').map_or(cut, |newline| newline + 1);
    text.truncate(cut);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_oversized_answer_is_cut_to_fit() {
        // Control characters escape to six bytes each in JSON.
        let line = "\u{1}".repeat(1023) + "\n";
        let text = line.repeat(1024);
        let answer = fit(CheckoutAnswer::Diff(CheckoutDiff {
            path: "a".to_owned(),
            area: CheckoutArea::Unstaged,
            text,
            truncated: false,
            binary: false,
        }));
        assert!(encoded_answer_len(&answer) <= MAX_CHECKOUT_ANSWER_BYTES);
        let CheckoutAnswer::Diff(diff) = answer else {
            panic!("still a diff");
        };
        assert!(diff.truncated);
        assert!(diff.text.ends_with('\n'));
    }

    #[test]
    fn git_errors_become_typed_refusals() {
        let refused = |error| match refusal(&error) {
            CheckoutAnswer::Refused(refusal) => refusal.code,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            refused(CheckoutError::NotARepository),
            CheckoutRefusalCode::NotARepository
        );
        assert_eq!(
            refused(CheckoutError::NoPullRequest),
            CheckoutRefusalCode::NoPullRequest
        );
        assert_eq!(
            refused(CheckoutError::Io("denied".to_owned())),
            CheckoutRefusalCode::ReadFailed
        );
        assert_eq!(
            refused(CheckoutError::GitUnavailable),
            CheckoutRefusalCode::GitUnavailable
        );
        assert_eq!(git_area(CheckoutArea::Unknown), None);
    }
}
