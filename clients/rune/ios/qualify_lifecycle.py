"""OS lifecycle half of iOS qualification: background/foreground of the real
UIKit scene, and a relaunch that must reconnect from the saved identity alone.
Bound onto qualify.Qualification; qualify.py supplies the shared names."""

import json
import re

SESSION = INPUT_GATE = MARKER = QUERY_ATTEMPTS = marker_command = None


def bind(**names):
    """Take qualify.py's constants without importing it back (no package)."""
    globals().update(names)


def background_frames(receipt):
    if not isinstance(receipt, dict) or type(receipt.get("schema")) is not int or receipt["schema"] != 1:
        raise ValueError("invalid native lifecycle receipt schema")
    frames = receipt.get("background_frames")
    if type(frames) is not int or frames <= 0:
        raise ValueError("invalid native lifecycle background frames")
    return frames


def validate_cycle(background, resumed):
    baseline = background_frames(background)
    recorded = background_frames(resumed)
    frames = resumed.get("resumed_frames")
    if (recorded != baseline or type(frames) is not int or frames <= baseline
            or resumed.get("marker_seen") is not True
            or resumed.get("foreground_marker") != foreground_marker(background)):
        raise ValueError("native lifecycle did not resume the same live terminal")


def foreground_marker(receipt):
    if not isinstance(receipt, dict) or type(receipt.get("schema")) is not int or receipt["schema"] != 1:
        raise ValueError("invalid native lifecycle foreground schema")
    marker = receipt.get("foreground_marker")
    if not isinstance(marker, str) or not re.fullmatch(
            r"[0-9A-F]{8}(?:-[0-9A-F]{4}){3}-[0-9A-F]{12}", marker):
        raise ValueError("invalid native lifecycle foreground marker")
    return marker


def cycle_scene(self, documents, pid, prefix=""):
    # Drive the actual UIKit scene to background/foreground on our own
    # simulator. An in-app state toggle is not OS lifecycle evidence.
    background = documents / "rune-background.json"
    background.unlink(missing_ok=True)
    # Home is already running; cold Settings startup can stall its launch RPC.
    # Home twice is still Home: a stalled call may be retried.
    self.simctl("launch", self.udid, "com.apple.springboard", attempts=QUERY_ATTEMPTS)
    self.await_scene_report(background, pid, "native scene did not acknowledge OS backgrounding")
    background_data = background.read_bytes()
    receipt = json.loads(background_data)
    background_frames(receipt)
    marker = foreground_marker(receipt)
    retained_background = self.out / (prefix + background.name)
    retained_background.write_bytes(background_data)
    self.require_alive(pid)
    lifecycle = documents / "rune-lifecycle.json"
    lifecycle.unlink(missing_ok=True)
    foreground = documents / "rune-foreground.json"
    foreground.unlink(missing_ok=True)
    self.simctl("launch", self.udid, self.bundle_id)
    self.await_scene_report(foreground, pid, "no native terminal input after foregrounding")
    ready = foreground.read_bytes()
    submission = json.loads(ready)
    if foreground_marker(submission) != marker or submission.get("input_through_native") is not True:
        raise ValueError("no native input for this background transition")
    (self.out / (prefix + foreground.name)).write_bytes(ready)
    self.await_scene_report(lifecycle, pid, "no presented frame with fresh post-resume output")
    resumed_data = lifecycle.read_bytes()
    validate_cycle(json.loads(retained_background.read_bytes()), json.loads(resumed_data))
    (self.out / (prefix + lifecycle.name)).write_bytes(resumed_data)

def resume_identity(self, original):
    # New process, no ticket/configuration launch argument: only saved
    # public preferences plus Keychain token and held key may reconnect.
    self.finish_connection_diagnostics()
    self.simctl("terminate", self.udid, self.bundle_id, timeout=60)
    self.preserve_connection_diagnostics(prefixes=("",))
    for name in ("rune-qualification.json", "rune-tree.json", INPUT_GATE):
        (self.documents / name).unlink(missing_ok=True)
    marker = MARKER + "_RESUMED"
    self.diagnostic_prefixes.append("resume-")
    launched = self.simctl("launch", self.udid, self.bundle_id, "--qualification-resume",
        "--qualification-session", SESSION, "--qualification-input", marker_command(marker),
        "--qualification-marker", marker, timeout=120)
    match = re.search(rf"^{re.escape(self.bundle_id)}: ([0-9]+)$", launched, re.MULTILINE)
    if not match:
        raise ValueError("simulator did not report the resumed app PID")
    self.diagnostic_pid = int(match[1])
    report = self.collect_report(self.diagnostic_pid, resumed=True)
    if report["key_id"] != original["key_id"]:
        raise ValueError("relaunch did not use the same saved device identity")
    return report
