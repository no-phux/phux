//! Films a screen, or the front window of a program, for some seconds and says how
//! that went: `cargo run --release -p phux-screen --example film -- SECONDS FILE.jpg
//! PROGRAM`.
#![allow(clippy::print_stdout, reason = "that is what it is for")]

#[cfg(target_os = "macos")]
fn main() -> std::io::Result<()> {
    use std::io::Error;
    use std::time::{Duration, Instant};

    use phux_screen::{Film, Of};

    let mut args = std::env::args().skip(1);
    let seconds = args.next().and_then(|said| said.parse().ok()).unwrap_or(5);
    let (to, program) = (args.next(), args.next());
    let began = Instant::now();
    let all = phux_screen::windows();
    println!("locked: {}", phux_screen::is_locked());
    println!("{} windows, listed in {:?}", all.len(), began.elapsed());
    let of = match program {
        None => Of::screen(objc2_core_graphics::CGMainDisplayID()),
        Some(name) => {
            let window = all.iter().find(|window| window.program == name);
            Of::window(window.ok_or_else(|| Error::other("it has no window"))?)
        }
    };
    println!("{of:?}");
    let began = Instant::now();
    let film = Film::of(of, 60, 2560)?;
    println!("began after {:?}", began.elapsed());
    let ends = Instant::now() + Duration::from_secs(seconds);
    let (mut after, mut count, mut jpeg, mut png) = (0, 0_u32, Duration::ZERO, Duration::ZERO);
    let (mut bytes, mut last) = ((0, 0), None);
    while Instant::now() < ends {
        let Some((number, picture)) = film.next(after, Duration::from_millis(500))? else {
            continue;
        };
        if last.is_none() {
            println!(
                "first picture after {:?}, {:?}",
                began.elapsed(),
                picture.sides()
            );
        }
        (after, count) = (number, count + 1);
        let from = Instant::now();
        let small = picture.jpeg(0.8, 1)?;
        jpeg += from.elapsed();
        bytes.0 += small.len();
        last = Some(small);
        if count <= 10 {
            let from = Instant::now();
            bytes.1 += picture.png(1)?.len();
            png += from.elapsed();
        }
    }
    let some = count.max(1);
    println!("{count} pictures taken of {after} that macOS made in {seconds} s");
    println!(
        "JPEG: {:?} and {} KB each",
        jpeg / some,
        bytes.0 / 1000 / some as usize
    );
    println!(
        "PNG: {:?} and {} KB each",
        png / some.min(10),
        bytes.1 / 1000 / some.min(10) as usize
    );
    if let (Some(to), Some(jpeg)) = (to, last) {
        std::fs::write(to, jpeg)?;
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn main() {}
