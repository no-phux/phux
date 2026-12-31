//! A process's descendants: whether any of them runs outside the
//! foreground process group. Only pids and pgids are read.

/// Whether a process under `root` runs outside process group `foreground`.
///
/// That is a job the shell put in the background, or a command a program
/// detached into its own group. A failed query is "no".
#[must_use]
pub fn background_descendant(root: i32, foreground: i32) -> bool {
    root > 0
        && outside_group(root, foreground, child_pids, |pid| {
            nix::unistd::getpgid(Some(nix::unistd::Pid::from_raw(pid)))
                .ok()
                .map(nix::unistd::Pid::as_raw)
        })
}

/// The pure walk behind [`background_descendant`], bounded so a fork bomb
/// can't stall the detector tick.
fn outside_group(
    root: i32,
    foreground: i32,
    children: impl Fn(i32) -> Vec<i32>,
    pgid: impl Fn(i32) -> Option<i32>,
) -> bool {
    const MAX_VISITED: usize = 512;
    let mut stack = children(root);
    let mut visited = 0;
    while let Some(pid) = stack.pop() {
        visited += 1;
        if visited > MAX_VISITED {
            return false;
        }
        if pgid(pid).is_some_and(|group| group != foreground) {
            return true;
        }
        stack.extend(children(pid));
    }
    false
}

/// `leader` and its descendants in its own process group.
///
/// One job, parents before children: a foreground program and the
/// children it runs in its group. Empty for an impossible pid; at most
/// 512 processes are walked, so a fork bomb can't stall the caller.
#[must_use]
pub fn group_members(leader: i32) -> Vec<i32> {
    let pgid = |pid: i32| {
        nix::unistd::getpgid(Some(nix::unistd::Pid::from_raw(pid)))
            .ok()
            .map(nix::unistd::Pid::as_raw)
    };
    in_group(process_tree(leader), leader, pgid)
}

/// The pure filter behind [`group_members`].
fn in_group(tree: Vec<i32>, leader: i32, pgid: impl Fn(i32) -> Option<i32>) -> Vec<i32> {
    tree.into_iter()
        .filter(|pid| pgid(*pid) == Some(leader))
        .collect()
}

/// Most processes [`process_tree`] returns, so a fork bomb can't stall the
/// detector tick.
const MAX_TREE: usize = 512;

/// `root` and its descendants, parents before children, at most 512 of
/// them. Empty for an impossible pid; a process that
/// vanished mid-walk simply lists no children.
#[must_use]
pub(super) fn process_tree(root: i32) -> Vec<i32> {
    if root <= 0 {
        return Vec::new();
    }
    walk_tree(root, child_pids)
}

/// The pure walk behind [`process_tree`], breadth first.
fn walk_tree(root: i32, children: impl Fn(i32) -> Vec<i32>) -> Vec<i32> {
    let mut tree = vec![root];
    let mut next = 0;
    while let Some(&pid) = tree.get(next) {
        next += 1;
        let room = MAX_TREE.saturating_sub(tree.len());
        tree.extend(children(pid).into_iter().take(room));
    }
    tree
}

/// What [`ancestry`] read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ancestry {
    /// The process, its ancestors nearest first, then its session leader.
    pub pids: Vec<i32>,
    /// The walk reached init, so a process not listed is no ancestor.
    pub complete: bool,
}

/// `pid`, its ancestors nearest first, then its session leader.
///
/// What tells which resource's process started it. The leader still tells it
/// for a process whose parent exited. Ends at a query that fails.
#[must_use]
pub fn ancestry(pid: i32) -> Ancestry {
    const MAX_ANCESTORS: usize = 64;
    let mut pids: Vec<i32> = std::iter::successors(Some(pid).filter(|pid| *pid > 1), |pid| {
        super::start::parent(*pid).filter(|parent| *parent > 1)
    })
    .take(MAX_ANCESTORS)
    .collect();
    let complete = pids
        .last()
        .and_then(|oldest| super::start::parent(*oldest))
        .is_some_and(|parent| parent <= 1);
    if pid > 0
        && let Ok(leader) = nix::unistd::getsid(Some(nix::unistd::Pid::from_raw(pid)))
    {
        pids.push(leader.as_raw());
    }
    Ancestry { pids, complete }
}

/// The pids of [`ancestry`].
#[must_use]
pub fn lineage(pid: i32) -> Vec<i32> {
    ancestry(pid).pids
}

/// The processes that this one is the parent of, with those that ended and that
/// nobody waited for. Empty when the system does not say.
#[must_use]
pub fn children() -> Vec<i32> {
    child_pids(nix::unistd::getpid().as_raw())
}

#[cfg(target_os = "linux")]
/// Every thread's `children` list: a child forked off a worker thread
/// is listed under that thread, not the leader.
fn child_pids(pid: i32) -> Vec<i32> {
    let Ok(tasks) = std::fs::read_dir(format!("/proc/{pid}/task")) else {
        return Vec::new();
    };
    tasks
        .flatten()
        .filter_map(|task| std::fs::read_to_string(task.path().join("children")).ok())
        .flat_map(|list| {
            list.split_whitespace()
                .filter_map(|pid| pid.parse().ok())
                .collect::<Vec<_>>()
        })
        .collect()
}

#[cfg(target_os = "macos")]
/// `proc_listchildpids`, sized by a first call that counts.
fn child_pids(pid: i32) -> Vec<i32> {
    // SAFETY: a null buffer of size 0 only asks for the count.
    let count = unsafe { libc::proc_listchildpids(pid, std::ptr::null_mut(), 0) };
    let Ok(count) = usize::try_from(count) else {
        return Vec::new();
    };
    // Room for children forked between the two calls.
    let mut pids = vec![0i32; count + 16];
    let Ok(bytes) = i32::try_from(pids.len() * size_of::<i32>()) else {
        return Vec::new();
    };
    // SAFETY: `pids` is a live buffer of exactly `bytes` bytes.
    let filled = unsafe { libc::proc_listchildpids(pid, pids.as_mut_ptr().cast(), bytes) };
    let Ok(filled) = usize::try_from(filled) else {
        return Vec::new();
    };
    pids.truncate(filled.min(pids.len()));
    pids.retain(|&child| child > 0);
    pids
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
const fn child_pids(_pid: i32) -> Vec<i32> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_TREE, ancestry, group_members, in_group, lineage, outside_group, process_tree,
        walk_tree,
    };

    #[test]
    fn a_tree_lists_the_root_then_its_descendants_and_stays_bounded() {
        assert_eq!(walk_tree(1, children), vec![1, 2, 3, 4]);
        // Every process has two children: the walk stops at the bound.
        let wide = walk_tree(1, |pid| vec![pid * 2, pid * 2 + 1]);
        assert_eq!(wide.len(), MAX_TREE);
        assert!(process_tree(0).is_empty() && process_tree(-1).is_empty());
        let me = i32::try_from(std::process::id()).unwrap();
        assert_eq!(process_tree(me).first(), Some(&me));
    }

    #[test]
    fn lineage_starts_at_the_process_and_names_its_parent_and_session() {
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let pid = i32::try_from(child.id()).unwrap();
        let pids = lineage(pid);
        let _ = child.kill();
        let _ = child.wait();
        assert_eq!(
            pids[..2],
            [pid, i32::try_from(std::process::id()).unwrap()],
            "{pids:?}"
        );
        let session = nix::unistd::getsid(None).unwrap().as_raw();
        assert_eq!(pids.last(), Some(&session));
        assert!(lineage(0).is_empty() && lineage(-1).is_empty());
        let me = nix::unistd::getpid().as_raw();
        assert!(ancestry(me).complete && !ancestry(0).complete);
    }

    /// shell 1 → leader 2 (group 2) → helper 3 (group 2) and detached 4 (group 4).
    fn children(pid: i32) -> Vec<i32> {
        match pid {
            1 => vec![2],
            2 => vec![3, 4],
            _ => vec![],
        }
    }

    #[test]
    fn a_group_is_its_leader_and_the_descendants_it_kept() {
        // Leader 2 kept helper 3; 4 detached into its own group.
        let pgid = |pid| Some(if pid == 4 { 4 } else { 2 });
        assert_eq!(in_group(vec![2, 3, 4], 2, pgid), vec![2, 3]);
        assert_eq!(in_group(vec![2, 3], 2, |_| None), Vec::<i32>::new());
        let me = i32::try_from(std::process::id()).unwrap();
        let mine = nix::unistd::getpgid(None).unwrap().as_raw();
        assert_eq!(group_members(me).first() == Some(&me), me == mine);
        assert!(group_members(0).is_empty());
    }

    #[test]
    fn only_a_process_outside_the_foreground_group_is_background() {
        let detached = |pid| Some(if pid == 4 { 4 } else { 2 });
        assert!(outside_group(1, 2, children, detached));
        let attached = |_| Some(2);
        assert!(!outside_group(1, 2, children, attached));
        // A process that vanished mid-walk is no evidence.
        assert!(!outside_group(1, 2, children, |pid| (pid != 4).then_some(2)));
    }
}
