//! Evidence from this native window only; never a desktop capture.
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::time::Instant;

use rune::{FramePixels, Runtime, WindowHandle};
use serde_json::{Value, json};

use crate::desk::Desk;

#[derive(Clone, Debug)]
pub(super) struct Output {
    pub dir: PathBuf,
    errors: Sender<String>,
    errors_sent: Arc<AtomicUsize>,
}

impl Output {
    pub(super) fn new(dir: PathBuf, errors: Sender<String>) -> Self {
        Self {
            dir,
            errors,
            errors_sent: Arc::new(AtomicUsize::new(0)),
        }
    }

    pub(super) fn error(&self, reason: impl Into<String>) {
        if self.errors_sent.fetch_add(1, Ordering::Relaxed) >= 64 {
            return;
        }
        let reason = reason.into();
        let _ = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join("errors.jsonl"))
            .and_then(|mut file| writeln!(file, "{}", json!({"error": reason})));
        let _ = self.errors.send(reason);
    }

    pub(super) fn json(&self, name: &str, value: &Value) {
        if let Err(error) = write_json(&self.dir.join(name), value) {
            self.error(error);
        }
    }

    pub(super) fn pixels(&self, phase: &str, result: Result<FramePixels, rune::CaptureError>) {
        match result {
            Ok(pixels) => self.save_pixels(phase, &pixels),
            Err(error) => self.error(format!("{phase}: native capture failed: {error}")),
        }
    }

    pub(super) fn presentation(&self, frame: &rune::FramePresented) {
        let line = json!({
            "seq": frame.seq(), "window": frame.window(),
            "presented": frame.presented_at().is_some(),
            "at": frame.presented_at().map(|t| format!("{t:?}")),
        });
        let result = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join("presentations.jsonl"))
            .and_then(|mut file| writeln!(file, "{line}"));
        if let Err(error) = result {
            self.error(error.to_string());
        }
    }

    fn save_pixels(&self, phase: &str, pixels: &FramePixels) {
        if pixels.rgba.len() > 64 * 1024 * 1024 {
            return self.error("native frame exceeds 64 MiB capture bound");
        }
        let Some(png) = pixels.to_png() else {
            return self.error("native pixels could not be encoded");
        };
        if let Err(error) = std::fs::write(self.dir.join(format!("{phase}.png")), png) {
            self.error(error.to_string());
        }
        self.json(
            &format!("{phase}.pixels.json"),
            &json!({
                "width": pixels.width, "height": pixels.height, "scale": pixels.scale,
                "source": "Tx::capture_frame: this native window's next rendered surface",
            }),
        );
    }

    pub(super) fn snapshot(
        &self,
        phase: &str,
        rt: &Runtime<Desk>,
        window: &WindowHandle,
        start: Instant,
    ) {
        let elements: Vec<_> = rt.elements().iter().map(element).collect();
        let placement = window.placement().map(|p| {
            json!({
                "position": p.position, "content_size": p.content_size, "scale": p.scale,
                "minimized": p.minimized, "full_screen": p.full_screen,
            })
        });
        let raw = window.with_raw_handle(|h| format!("{:?}", h.as_raw()));
        let accessibility =
            match serde_json::from_str::<Value>(&rt.accessibility_json().to_string()) {
                Ok(tree) => tree,
                Err(error) => {
                    return self.error(format!("{phase}: accessibility snapshot: {error}"));
                }
            };
        self.json(&format!("{phase}.json"), &json!({
            "phase": phase, "elapsed_ms": start.elapsed().as_millis(), "pid": std::process::id(),
            "window_key": window.key(), "window_number": window.window_number(),
            "ready": window.is_ready(), "native_handle": raw.ok(), "placement": placement,
            "native_focus": super::native::focus(window),
            "focus_key": rt.presented_focus_key(), "elements": elements,
            "accessibility": accessibility, "client": rt.state.qualification_observation(),
            "scope": "native Rune window; in-process input; OS input/clipboard/AX transport untested",
        }));
    }
}

fn element(e: &rune::ElementInfo) -> Value {
    json!({
        "key": e.key, "path": e.path, "role": e.role, "label": e.label, "text": e.text,
        "rect": e.rect, "visible": e.visible, "focused": e.focused, "exiting": e.exiting,
        "edit_range": e.edit_range, "selected": e.selected,
    })
}

pub(super) fn write_json(path: &Path, value: &Value) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    if bytes.len() > 4 * 1024 * 1024 {
        return Err("qualification JSON exceeds 4 MiB evidence bound".into());
    }
    std::fs::write(path, bytes).map_err(|e| e.to_string())
}
