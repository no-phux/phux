use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// Looks until `is_over`. A keeper opens the store once, so of two that have it
/// one after the other, and the first one still, both had it at the same time.
pub(super) fn by_one_at_a_time(store: &Path, is_over: &AtomicBool) {
    let (mut looks, mut open) = (0, 0);
    while !is_over.load(Ordering::SeqCst) {
        looks += 1;
        let having: Vec<u32> = processes().filter(|&pid| has(pid, store)).collect();
        open += usize::from(!having.is_empty());
        for (at, &one) in having.iter().enumerate() {
            for &other in having.iter().skip(at + 1) {
                let both = has(other, store) && has(one, store);
                assert!(!both, "{one} and {other} have the store open");
            }
        }
    }
    println!("looked {looks} times who has the store open, and {open} times somebody had");
    assert!(open > 0, "nobody was seen with the store open");
}

fn processes() -> impl Iterator<Item = u32> {
    let all = std::fs::read_dir("/proc").unwrap();
    all.filter_map(|one| one.ok()?.file_name().to_str()?.parse().ok())
}

/// One that ends, or that is somebody else's, has nothing open.
fn has(pid: u32, store: &Path) -> bool {
    let Ok(open) = std::fs::read_dir(format!("/proc/{pid}/fd")) else {
        return false;
    };
    open.flatten()
        .any(|file| std::fs::read_link(file.path()).is_ok_and(|to| to == store))
}
