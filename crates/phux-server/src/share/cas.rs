//! Compare-and-swap publish, edit, remove, and move.
//!
//! The caller holds the share lock for the whole function, so two `SHARE`
//! writers cannot both observe the same revision and both publish.

use std::os::fd::AsFd;

use phux_beneath::{
    NodeKind, ensure_parent, open_parent, rename_at, stat_fd, stat_name, unlink_name,
};
use phux_protocol::share::{MAX_SHARE_DATA, MAX_SHARE_FILE, ShareAnswer, ShareCode};
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::db::{self, IdemWrite};
use super::store::{Inner, Record, Stage, map_write, read_slice, share_path};

pub(super) struct WriteReq<'a> {
    pub path: &'a str,
    pub if_absent: bool,
    pub key: Option<&'a str>,
    pub offset: u64,
    pub data: &'a [u8],
    pub end: bool,
    pub base_rev: Option<u64>,
}

pub(super) fn write(
    inner: &mut Inner,
    share: &str,
    credential: &str,
    req: &WriteReq<'_>,
) -> ShareAnswer {
    let Ok(path) = share_path(req.path) else {
        return db::error(ShareCode::InvalidPath);
    };
    if req.data.len() > MAX_SHARE_DATA {
        return db::error(ShareCode::TooLarge);
    }
    let hash = request_hash(req);
    let key = req.key.filter(|key| !key.is_empty());
    if let Some(key) = key
        && let Some(answer) = idempotent_hit(inner, credential, share, key, &hash, path.as_str())
    {
        return answer;
    }
    let stage = match absorb(inner, &path, req) {
        Ok(stage) => stage,
        Err(answer) => return answer,
    };
    if !req.end {
        let size = stage.written;
        inner.insert_stage(path.as_str().to_owned(), stage);
        let seq = db::seq(inner.db()).unwrap_or(0);
        return ShareAnswer::Write {
            rev: 0,
            sha256: String::new(),
            size,
            seq,
            staged: true,
        };
    }
    publish(
        inner,
        stage,
        &Publish {
            share,
            credential,
            key,
            hash: &hash,
            path: &path,
            if_absent: req.if_absent,
            base_rev: req.base_rev,
        },
    )
}

fn idempotent_hit(
    inner: &mut Inner,
    credential: &str,
    share: &str,
    key: &str,
    hash: &str,
    path: &str,
) -> Option<ShareAnswer> {
    let hit = db::idempotent(inner.db(), credential, share, key).ok()??;
    if hit.hash != hash {
        return Some(db::error(ShareCode::Conflict));
    }
    if let ShareAnswer::Write { staged: false, .. } = &hit.answer {
        inner.discard_stage(path);
    }
    Some(hit.answer)
}

fn absorb(
    inner: &mut Inner,
    path: &phux_protocol::share::path::SharePath,
    req: &WriteReq<'_>,
) -> Result<Stage, ShareAnswer> {
    if req.offset == 0 {
        inner.discard_stage(path.as_str());
        return start_stage(inner, path, req);
    }
    let Some(mut stage) = inner.take_stage(path.as_str()) else {
        return Err(db::error(ShareCode::Forbidden));
    };
    if stage.written != req.offset {
        inner.insert_stage(path.as_str().to_owned(), stage);
        return Err(db::error(ShareCode::Forbidden));
    }
    if let Err(answer) = append_chunk(&mut stage, req.data) {
        inner.insert_stage(path.as_str().to_owned(), stage);
        return Err(answer);
    }
    if req.if_absent {
        stage.if_absent = true;
    }
    Ok(stage)
}

fn start_stage(
    inner: &Inner,
    path: &phux_protocol::share::path::SharePath,
    req: &WriteReq<'_>,
) -> Result<Stage, ShareAnswer> {
    if req.data.len() as u64 > MAX_SHARE_FILE {
        return Err(db::error(ShareCode::TooLarge));
    }
    let file = phux_beneath::stage_in_parent(inner.root(), path.as_rel())
        .map_err(|error| db::error(map_write(error.kind())))?;
    let mut stage = Stage {
        file,
        written: 0,
        hasher: Sha256::new(),
        if_absent: req.if_absent,
    };
    append_chunk(&mut stage, req.data)?;
    Ok(stage)
}

fn append_chunk(stage: &mut Stage, data: &[u8]) -> Result<(), ShareAnswer> {
    if stage.written + data.len() as u64 > MAX_SHARE_FILE {
        return Err(db::error(ShareCode::TooLarge));
    }
    stage
        .file
        .append_at(stage.written, data)
        .map_err(|error| db::error(map_write(error.kind())))?;
    stage.hasher.update(data);
    stage.written += data.len() as u64;
    Ok(())
}

struct Publish<'a> {
    share: &'a str,
    credential: &'a str,
    key: Option<&'a str>,
    hash: &'a str,
    path: &'a phux_protocol::share::path::SharePath,
    if_absent: bool,
    base_rev: Option<u64>,
}

fn publish(inner: &mut Inner, stage: Stage, job: &Publish<'_>) -> ShareAnswer {
    let opened = match inner.reconcile(job.path) {
        Ok(opened) => opened,
        Err(code) => return db::error(code),
    };
    let if_absent = job.if_absent || stage.if_absent;
    if let Err(answer) = expect_rev(
        opened.as_ref().map(|opened| &opened.record),
        if_absent,
        job.base_rev,
    ) {
        return answer;
    }
    let rev = opened
        .as_ref()
        .map_or(1, |opened| opened.record.rev.saturating_add(1));
    let sha = hex::encode(stage.hasher.finalize());
    let name = job.path.as_rel().file_name().to_owned();
    let written = match stage.file.publish(&name, if_absent) {
        Ok(written) => written,
        Err(error) => return db::error(map_write(error.kind())),
    };
    let idem = job.key.map(|key| IdemWrite {
        credential: job.credential,
        share: job.share,
        key,
        hash: job.hash,
    });
    let path_text = job.path.as_str().to_owned();
    let size = written.size;
    let mtime = written.mtime;
    let nsec = written.mtime_nsec;
    let ino = written.ino;
    let stored = sha.clone();
    let answer = db::commit_answer(
        inner.db(),
        |conn| {
            db::upsert_file(
                conn,
                &db::Saved {
                    path: &path_text,
                    rev,
                    sha256: &stored,
                    size,
                    mtime,
                    mtime_nsec: nsec,
                    ino,
                    origin: db::ORIGIN_WRITE,
                },
            )
        },
        |seq| ShareAnswer::Write {
            rev,
            sha256: stored.clone(),
            size,
            seq,
            staged: false,
        },
        idem,
    );
    answer.map_or_else(
        |_| db::error(ShareCode::Forbidden),
        |answer| {
            inner.remember_written(
                &phux_beneath::FileStat {
                    size,
                    mtime,
                    mtime_nsec: nsec,
                    ino,
                    kind: NodeKind::File,
                    nlink: 1,
                },
                &sha,
            );
            answer
        },
    )
}

pub(super) fn edit(
    inner: &mut Inner,
    path: &str,
    old: &[u8],
    new: &[u8],
    base_rev: Option<u64>,
) -> ShareAnswer {
    let Ok(parsed) = share_path(path) else {
        return db::error(ShareCode::InvalidPath);
    };
    if old.is_empty() {
        return db::error(ShareCode::Forbidden);
    }
    let opened = match inner.reconcile(&parsed) {
        Ok(Some(opened)) => opened,
        Ok(None) => return db::error(ShareCode::NotFound),
        Err(code) => return db::error(code),
    };
    if opened.record.too_large {
        return db::error(ShareCode::TooLarge);
    }
    if let Err(answer) = expect_rev(Some(&opened.record), false, base_rev) {
        return answer;
    }
    let Ok(len) = usize::try_from(opened.record.size) else {
        return db::error(ShareCode::TooLarge);
    };
    let bytes = match read_slice(&opened.file, 0, len, opened.record.size) {
        Ok(bytes) => bytes,
        Err(code) => return db::error(code),
    };
    if occurrences(&bytes, old) != 1 {
        return db::error(ShareCode::Forbidden);
    }
    let next = replace_once(&bytes, old, new);
    if next.len() as u64 > MAX_SHARE_FILE {
        return db::error(ShareCode::TooLarge);
    }
    let rev = opened.record.rev;
    let answer = write(
        inner,
        "",
        "",
        &WriteReq {
            path,
            if_absent: false,
            key: None,
            offset: 0,
            data: &next,
            end: true,
            base_rev: Some(rev),
        },
    );
    match answer {
        ShareAnswer::Write {
            rev,
            sha256,
            size,
            seq,
            staged: false,
        } => ShareAnswer::Edited {
            path: path.to_owned(),
            rev,
            sha256,
            size,
            seq,
        },
        other => other,
    }
}

pub(super) fn remove(inner: &mut Inner, path: &str, base_rev: Option<u64>) -> ShareAnswer {
    let Ok(path) = share_path(path) else {
        return db::error(ShareCode::InvalidPath);
    };
    let opened = match inner.reconcile(&path) {
        Ok(Some(opened)) => opened,
        Ok(None) => return db::error(ShareCode::NotFound),
        Err(code) => return db::error(code),
    };
    if let Err(answer) = expect_rev(Some(&opened.record), false, base_rev) {
        return answer;
    }
    let (parent, name) = match open_parent(inner.root(), path.as_rel()) {
        Ok(parent) => parent,
        Err(error) => return db::error(map_write(error.kind())),
    };
    if let Err(answer) = refuse_special(&parent, &name) {
        return answer;
    }
    if let Err(error) = unlink_name(parent.as_fd(), &name) {
        return db::error(map_write(error.kind()));
    }
    inner.discard_stage(path.as_str());
    let text = path.as_str().to_owned();
    db::commit_answer(
        inner.db(),
        |conn| db::delete_file(conn, &text),
        |seq| ShareAnswer::Removed {
            path: text.clone(),
            seq,
        },
        None,
    )
    .unwrap_or_else(|_| db::error(ShareCode::Forbidden))
}

pub(super) fn move_path(
    inner: &mut Inner,
    from: &str,
    to: &str,
    from_rev: Option<u64>,
    to_rev: Option<u64>,
) -> ShareAnswer {
    let Ok(from) = share_path(from) else {
        return db::error(ShareCode::InvalidPath);
    };
    let Ok(to) = share_path(to) else {
        return db::error(ShareCode::InvalidPath);
    };
    if from.as_str() == to.as_str() {
        return db::error(ShareCode::Forbidden);
    }
    let source = match inner.reconcile(&from) {
        Ok(Some(opened)) => opened,
        Ok(None) => return db::error(ShareCode::NotFound),
        Err(code) => return db::error(code),
    };
    if let Some(expected) = from_rev
        && expected != source.record.rev
    {
        return db::stale(source.record.rev, source.record.sha256);
    }
    let dest = match inner.reconcile(&to) {
        Ok(opened) => opened,
        Err(code) => return db::error(code),
    };
    if let Err(answer) = destination_ok(dest.as_ref().map(|opened| &opened.record), to_rev) {
        return answer;
    }
    let (src_parent, src_name) = match open_parent(inner.root(), from.as_rel()) {
        Ok(parent) => parent,
        Err(error) => return db::error(map_write(error.kind())),
    };
    if let Err(answer) = refuse_special(&src_parent, &src_name) {
        return answer;
    }
    let (dst_parent, dst_name) = match ensure_parent(inner.root(), to.as_rel()) {
        Ok(parent) => parent,
        Err(error) => return db::error(map_write(error.kind())),
    };
    if let Err(answer) = refuse_existing_dest(&dst_parent, &dst_name) {
        return answer;
    }
    if let Err(error) = rename_at(
        src_parent.as_fd(),
        &src_name,
        dst_parent.as_fd(),
        &dst_name,
        to.as_str(),
    ) {
        return db::error(map_write(error.kind()));
    }
    let moved = match phux_beneath::open_child(
        dst_parent.as_fd(),
        &dst_name,
        libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
    ) {
        Ok(fd) => fd,
        Err(error) => return db::error(map_write(error.kind())),
    };
    let Ok(stat) = stat_fd(moved.as_fd()) else {
        return db::error(ShareCode::Forbidden);
    };
    let rev = source
        .record
        .rev
        .max(dest.as_ref().map_or(0, |opened| opened.record.rev))
        .saturating_add(1);
    let sha = source.record.sha256;
    inner.discard_stage(from.as_str());
    inner.discard_stage(to.as_str());
    let from_text = from.as_str().to_owned();
    let to_text = to.as_str().to_owned();
    let stored = sha;
    db::commit_answer(
        inner.db(),
        |conn| {
            db::delete_file(conn, &from_text)?;
            db::upsert_file(
                conn,
                &db::Saved {
                    path: &to_text,
                    rev,
                    sha256: &stored,
                    size: stat.size,
                    mtime: stat.mtime,
                    mtime_nsec: stat.mtime_nsec,
                    ino: stat.ino,
                    origin: db::ORIGIN_WRITE,
                },
            )
        },
        |seq| ShareAnswer::Moved {
            from: from_text.clone(),
            to: to_text.clone(),
            rev,
            sha256: stored.clone(),
            seq,
        },
        None,
    )
    .unwrap_or_else(|_| db::error(ShareCode::Forbidden))
}

fn refuse_special(dir: &std::os::fd::OwnedFd, name: &str) -> Result<(), ShareAnswer> {
    let stat = stat_name(dir.as_fd(), name).map_err(|error| db::error(map_write(error.kind())))?;
    if stat.kind != NodeKind::File || stat.nlink > 1 {
        return Err(db::error(ShareCode::Forbidden));
    }
    Ok(())
}

fn refuse_existing_dest(dir: &std::os::fd::OwnedFd, name: &str) -> Result<(), ShareAnswer> {
    match stat_name(dir.as_fd(), name) {
        Ok(stat) if stat.kind == NodeKind::File && stat.nlink <= 1 => Ok(()),
        Ok(_) => Err(db::error(ShareCode::Forbidden)),
        Err(error) if error.kind() == phux_beneath::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(db::error(map_write(error.kind()))),
    }
}

fn destination_ok(dest: Option<&Record>, to_rev: Option<u64>) -> Result<(), ShareAnswer> {
    let rev = dest.map_or(0, |record| record.rev);
    let sha = dest.map_or(String::new(), |record| record.sha256.clone());
    match to_rev {
        None if dest.is_some() => Err(db::stale(rev, sha)),
        Some(expected) if expected != rev => Err(db::stale(rev, sha)),
        _ => Ok(()),
    }
}

pub(super) fn expect_rev(
    current: Option<&Record>,
    if_absent: bool,
    base_rev: Option<u64>,
) -> Result<(), ShareAnswer> {
    let rev = current.map_or(0, |record| record.rev);
    let sha = current.map_or(String::new(), |record| record.sha256.clone());
    if if_absent && current.is_some() {
        return Err(db::stale(rev, sha));
    }
    if let Some(expected) = base_rev
        && expected != rev
    {
        return Err(db::stale(rev, sha));
    }
    Ok(())
}

fn occurrences(haystack: &[u8], needle: &[u8]) -> usize {
    if needle.is_empty() || haystack.len() < needle.len() {
        return 0;
    }
    haystack
        .windows(needle.len())
        .filter(|window| *window == needle)
        .count()
}

fn replace_once(haystack: &[u8], old: &[u8], new: &[u8]) -> Vec<u8> {
    let Some(pos) = haystack.windows(old.len()).position(|window| window == old) else {
        return haystack.to_vec();
    };
    let mut out = Vec::with_capacity(haystack.len() - old.len() + new.len());
    out.extend_from_slice(&haystack[..pos]);
    out.extend_from_slice(new);
    out.extend_from_slice(&haystack[pos + old.len()..]);
    out
}

fn request_hash(req: &WriteReq<'_>) -> String {
    #[derive(Serialize)]
    struct Hashed<'a> {
        op: &'static str,
        path: &'a str,
        if_absent: bool,
        offset: u64,
        data: &'a [u8],
        end: bool,
        base_rev: Option<u64>,
    }
    let bytes = serde_json::to_vec(&Hashed {
        op: "write",
        path: req.path,
        if_absent: req.if_absent,
        offset: req.offset,
        data: req.data,
        end: req.end,
        base_rev: req.base_rev,
    })
    .unwrap_or_default();
    hex::encode(Sha256::digest(bytes))
}
