//! A Rust process owning Blood terminal engines through the C ABI in `engine.blood`.
//! usage: host CORPUS   (link with libbvt.a)
use std::time::Instant;

unsafe extern "C" {
    fn bvt_new(cols: u32, rows: u32) -> u64;
    fn bvt_free(handle: u64) -> bool;
    fn bvt_feed(handle: u64, data: *const u8, len: usize) -> bool;
    fn bvt_resize(handle: u64, cols: u32, rows: u32) -> bool;
    fn bvt_row_text(handle: u64, row: u32, out: *mut u8, len: usize) -> i64;
    fn blood_thread_enter() -> i32;
    fn blood_thread_leave();
}

struct Engine(u64);

impl Engine {
    fn new(cols: u32, rows: u32) -> Self {
        // SAFETY: plain integers in, a table index out.
        let handle = unsafe { bvt_new(cols, rows) };
        assert_ne!(handle, 0);
        Self(handle)
    }
    fn feed(&mut self, data: &[u8]) {
        // SAFETY: `data` outlives the call and Blood does not keep it.
        assert!(unsafe { bvt_feed(self.0, data.as_ptr(), data.len()) });
    }
    fn resize(&mut self, cols: u32, rows: u32) {
        // SAFETY: plain integers.
        assert!(unsafe { bvt_resize(self.0, cols, rows) });
    }
    fn row(&mut self, row: u32) -> String {
        let mut out = vec![0; 4096];
        // SAFETY: `out` is exclusively ours for the call.
        let n = unsafe { bvt_row_text(self.0, row, out.as_mut_ptr(), out.len()) };
        out.truncate(usize::try_from(n).expect("live handle"));
        String::from_utf8(out).expect("utf-8").trim_end().to_owned()
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // SAFETY: the handle is ours and dropped once.
        unsafe { bvt_free(self.0) };
    }
}

fn rate(data: &[u8], chunk: usize) -> f64 {
    (0..3).map(|_| {
        let mut e = Engine::new(200, 60);
        let t = Instant::now();
        data.chunks(chunk).for_each(|c| e.feed(c));
        data.len() as f64 / t.elapsed().as_secs_f64() / 1048576.0
    }).fold(0.0, f64::max)
}

fn rss_mib() -> f64 {
    let pid = std::process::id().to_string();
    let out = std::process::Command::new("ps").args(["-o", "rss=", "-p", &pid]).output().expect("ps");
    String::from_utf8_lossy(&out.stdout).trim().parse::<f64>().expect("rss") / 1024.0
}

fn main() {
    let mut e = Engine::new(40, 5);
    e.feed(b"\x1b[31mhello\x1b[0m from Rust \xe4\xbd\xa0\xe5\xa5\xbd");
    e.resize(12, 5);
    println!("rows after reflow: {:?}", (0..3).map(|r| e.row(r)).collect::<Vec<_>>());

    let stale = Engine::new(80, 24).0; // dropped here
    // SAFETY: testing that a freed and a made-up handle are refused.
    println!("freed handle accepted: {}, made-up handle accepted: {}",
        unsafe { bvt_feed(stale, b"x".as_ptr(), 1) }, unsafe { bvt_feed(0xdead_beef, b"x".as_ptr(), 1) });

    let data = std::fs::read(std::env::args().nth(1).expect("corpus")).expect("read");
    println!("64 KiB writes {:.0} MiB/s, 256 B writes {:.0} MiB/s", rate(&data, 65536), rate(&data, 256));

    let part = &data[..200_000];
    let churn = |n: usize| (0..n).for_each(|_| Engine::new(80, 24).feed(part));
    churn(200);
    let before = rss_mib();
    churn(3000);
    println!("rss after 200 terminals {before:.1} MiB, after 3,200 {:.1} MiB", rss_mib());

    let t = Instant::now();
    let threads: Vec<_> = (0..4).map(|_| {
        let part = part.to_vec();
        std::thread::spawn(move || {
            // SAFETY: paired with `blood_thread_leave` on this thread.
            unsafe { blood_thread_enter() };
            for _ in 0..200 { Engine::new(80, 24).feed(&part); }
            // SAFETY: every engine this thread made is gone.
            unsafe { blood_thread_leave() };
        })
    }).collect();
    let ok = threads.into_iter().filter_map(|t| t.join().ok()).count();
    println!("{ok}/4 threads ran 200 terminals each in {:.2}s", t.elapsed().as_secs_f64());
}
