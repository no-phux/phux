//! Opt-in native-window evidence, never a headless host or an input/control listener.
//! `PHUX_RUNE_QUALIFICATION` names a bounded JSON schedule; normal launches do nothing.
mod native;
mod output;
mod plan;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rune::{App, AppHandle, WindowHandle};
use serde_json::json;

use crate::{desk::Desk, launch::Options};
use output::Output;
use plan::Plan;

/// Called only after the ordinary desktop callbacks and perf hook have been installed.
#[expect(
    clippy::print_stderr,
    reason = "explicit qualification failures are command-line errors"
)]
pub(crate) fn run(app: App<Desk>, options: &Options, opened: impl FnMut(&WindowHandle) + 'static) {
    let Some(path) = std::env::var_os("PHUX_RUNE_QUALIFICATION") else {
        return app.on_window(opened).run();
    };
    let result = prepare(Path::new(&path), options).and_then(|plan| {
        let (app, mut guard) = install(app, plan, opened)?;
        app.run();
        guard.finish()
    });
    if let Err(error) = result {
        eprintln!("native qualification: {error}");
        std::process::exit(2);
    }
}

fn prepare(path: &Path, options: &Options) -> Result<Plan, String> {
    let args: Vec<String> = std::env::args().collect();
    validate_launch(options, &args, rune::is_headless())?;
    for name in [
        "HOME",
        "XDG_CONFIG_HOME",
        "XDG_STATE_HOME",
        "XDG_DATA_HOME",
        "RUNE_PREFS_DIR",
    ] {
        let value = std::env::var_os(name)
            .ok_or_else(|| format!("qualification requires private {name}"))?;
        if !Path::new(&value).is_absolute() {
            return Err(format!("qualification {name} must be absolute"));
        }
    }
    if std::env::var("RUNE_OPEN_INACTIVE").as_deref() != Ok("1") {
        return Err("qualification requires RUNE_OPEN_INACTIVE=1; no global focus is taken".into());
    }
    Plan::read(path)
}

fn validate_launch(options: &Options, args: &[String], headless: bool) -> Result<(), String> {
    if headless || options.phone || options.socket.is_none() || options.phux.is_some() {
        return Err(
            "qualification needs native desktop --socket, no --phux/--phone/headless outputs"
                .into(),
        );
    }
    if !args.iter().any(|arg| arg == "--window-script") {
        return Err("qualification requires ordinary --window-script input replay".into());
    }
    Ok(())
}

#[derive(Debug)]
struct Guard {
    plan: Plan,
    output: Output,
    errors: Receiver<String>,
    stop: Sender<()>,
    worker: Option<JoinHandle<()>>,
}

impl Guard {
    fn finish(&mut self) -> Result<(), String> {
        self.stop_worker();
        let mut errors: Vec<_> = self.errors.try_iter().collect();
        for phase in &self.plan.captures {
            for suffix in ["json", "png", "pixels.json"] {
                let name = format!("{}.{suffix}", phase.name);
                if !self.output.dir.join(&name).is_file() {
                    errors.push(format!("missing native evidence {name}"));
                }
            }
        }
        output::write_json(
            &self.output.dir.join("status.json"),
            &json!({
                "completed": errors.is_empty(), "errors": errors, "pid": std::process::id(),
                "input_path": "ordinary --window-script on a native event loop",
                "os_input_clipboard_and_ax_transport_tested": false,
            }),
        )?;
        if !errors.is_empty() {
            return Err(errors.join("; "));
        }
        Ok(())
    }

    fn stop_worker(&mut self) {
        let _ = self.stop.send(());
        if let Some(worker) = self.worker.take()
            && worker.join().is_err()
        {
            self.output.error("qualification timer thread panicked");
        }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.stop_worker();
    }
}

fn install(
    app: App<Desk>,
    plan: Plan,
    opened: impl FnMut(&WindowHandle) + 'static,
) -> Result<(App<Desk>, Guard), String> {
    // Exclusive creation refuses accidental reuse/overwrite of another run's evidence.
    std::fs::create_dir(&plan.output).map_err(|e| format!("new qualification output: {e}"))?;
    let (errors_tx, errors) = mpsc::channel();
    let output = Output {
        dir: plan.output.clone(),
        errors: errors_tx,
    };
    let (ready_tx, ready_rx) = mpsc::channel();
    let (capture_tx, capture_rx) = mpsc::channel();
    let (stop, stopped) = mpsc::channel();
    let handle = app.handle();
    let timer_plan = plan.clone();
    let timer_output = output.clone();
    let worker = std::thread::Builder::new()
        .name("native-qualification".into())
        .spawn(move || {
            schedule(
                &timer_plan,
                &timer_output,
                &handle,
                &ready_rx,
                &capture_tx,
                &stopped,
            );
        })
        .map_err(|e| e.to_string())?;
    let guard = Guard {
        plan,
        output: output.clone(),
        errors,
        stop,
        worker: Some(worker),
    };
    let app = observe(native::configure(app), output, ready_tx, capture_rx, opened);
    Ok((app, guard))
}

fn observe(
    app: App<Desk>,
    output: Output,
    ready: Sender<(WindowHandle, Instant)>,
    captures: Receiver<String>,
    mut opened: impl FnMut(&WindowHandle) + 'static,
) -> App<Desk> {
    let native = Rc::new(RefCell::new(None));
    let created = Rc::clone(&native);
    let drawn_output = output.clone();
    let ready_output = output.clone();
    let mut presented = 0_u32;
    let mut start = None;
    app.on_window(move |window| {
        opened(window);
        *created.borrow_mut() = Some(window.clone());
    })
    .on_ready(move |window| {
        // Nonactivating order-front of our own window, never WindowHandle::focus/open.
        let raised = window.raise();
        ready_output.json(
            "ready.json",
            &json!({"pid": std::process::id(), "window": window.key(),
            "window_number": window.window_number(), "ready": window.is_ready(),
            "native_focus": native::focus(window), "raised_without_focus": raised}),
        );
    })
    .on_frame_drawn(move |rt| {
        // Compose, never drop the desktop's existing lifecycle/echo callback.
        rt.state.drawn();
        let binding = native.borrow();
        if let Some(window) = binding.as_ref() {
            let start = *start.get_or_insert_with(|| {
                let now = Instant::now();
                let _ = ready.send((window.clone(), now));
                now
            });
            for phase in captures.try_iter() {
                drawn_output.snapshot(&phase, rt, window, start);
            }
        }
    })
    .on_frame_presented(move |frame| {
        // Bounded per-frame presentation records, not a claim synthesized from submit times.
        if presented < 20_000 {
            output.presentation(frame);
            presented += 1;
        }
    })
}

#[derive(Debug)]
enum Event {
    Resize([u32; 2]),
    Capture(String),
}

fn schedule(
    plan: &Plan,
    output: &Output,
    app: &AppHandle<Desk>,
    ready: &Receiver<(WindowHandle, Instant)>,
    captures: &Sender<String>,
    stopped: &Receiver<()>,
) {
    let Ok((window, start)) = ready.recv_timeout(Duration::from_secs(10)) else {
        output.error("no ready native window within 10 seconds");
        return app.quit();
    };
    // Show only this owned window, without activation, even after an inactive bare launch.
    window.show();
    if let Some([x, y]) = plan.position {
        window.set_logical_position((f64::from(x), f64::from(y)));
    }
    let mut events: Vec<_> = plan
        .captures
        .iter()
        .map(|p| (p.at_ms, Event::Capture(p.name.clone())))
        .collect();
    events.extend(
        plan.resizes
            .iter()
            .map(|r| (r.at_ms, Event::Resize(r.size))),
    );
    events.sort_by_key(|(at, _)| *at);
    for (at, event) in events {
        if cancelled_until(stopped, start, at) {
            return;
        }
        match event {
            Event::Resize([w, h]) => window.resize_instant((w as f32, h as f32)),
            Event::Capture(phase) => request_capture(app, output, captures, phase),
        }
    }
    if !cancelled_until(stopped, start, plan.quit_after_ms) {
        app.update(|_, tx| tx.quit());
    }
}

fn cancelled_until(stopped: &Receiver<()>, start: Instant, at_ms: u64) -> bool {
    let wait = Duration::from_millis(at_ms).saturating_sub(start.elapsed());
    !matches!(
        stopped.recv_timeout(wait),
        Err(mpsc::RecvTimeoutError::Timeout)
    )
}

fn request_capture(
    app: &AppHandle<Desk>,
    output: &Output,
    captures: &Sender<String>,
    phase: String,
) {
    let output = output.clone();
    let captures = captures.clone();
    app.update(move |_, tx| {
        output.json(
            &format!("{phase}.request.json"),
            &json!({"pid": std::process::id(),
            "source": "native AppHandle::update -> Tx::capture_frame"}),
        );
        let _ = captures.send(phase.clone());
        tx.capture_frame(move |_: &mut Desk, pixels, _| output.pixels(&phase, pixels));
    });
}
