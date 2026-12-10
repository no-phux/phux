#!/usr/bin/env python3
"""Agent panes for phux, after the Rex sidecar and crab pond (phall1/rex-extensions).

  agents.py ensure          hook: open the pond and sidecar for $PHUX_TERMINAL_ID's agent
  agents.py sidecar @N      draw pane @N's agent until it exits: state, model, the turn, tools, changes
  agents.py pond SESSION    draw every agent in SESSION as a crab until none is left

phux supplies who runs where and in what state (`phux agent list`); Claude's transcript
supplies the model, context, prompt and tool calls; git supplies the changes.
"""
import fcntl
import json
import os
import re
import shutil
import subprocess
import sys
import time
from datetime import datetime, timezone
from pathlib import Path

# A server started by launchd or systemd may not have phux on PATH.
PHUX = os.environ.get("PHUX_BIN") or shutil.which("phux") or next(
    (p for p in (os.path.expanduser("~/.local/bin/phux"), os.path.expanduser("~/bin/phux"),
                 "/opt/homebrew/bin/phux", "/usr/local/bin/phux", "/opt/phux/bin/phux") if os.access(p, os.X_OK)),
    "phux")
STATE = Path(os.environ.get("XDG_STATE_HOME") or Path.home() / ".local/state") / "phux-agent-panes"
SCRIPT = str(Path(__file__).resolve())
# phux agent id prefix -> (label, main colour, light colour); the sidecar's palette.
AGENTS = {
    "claude": ("Claude", (217, 119, 87), (232, 173, 145)),
    "codex": ("Codex", (86, 124, 236), (150, 160, 245)),
    "opencode": ("OpenCode", (130, 140, 160), (200, 206, 216)),
    "pi": ("Pi", (232, 108, 172), (226, 158, 224)),
    "gemini": ("Gemini", (66, 133, 244), (140, 180, 250)),
}
DIM, RESET, BOLD = "\x1b[2m", "\x1b[0m", "\x1b[1m"
RED, YELLOW, GREEN = (235, 90, 80), (230, 190, 90), (120, 200, 120)


def fg(rgb):
    return "\x1b[38;2;%d;%d;%dm" % rgb


def agent_style(entry):
    aid = (entry.get("agent") or {}).get("id") or ""
    return next((style for key, style in AGENTS.items() if aid.startswith(key)), None)


def phux_agents():
    try:
        out = subprocess.run([PHUX, "agent", "list", "--json"], capture_output=True, text=True, timeout=5).stdout
        return json.loads(out).get("agents", [])
    except (OSError, ValueError, subprocess.TimeoutExpired):
        return []


def needs_you(entry):
    return entry.get("attention") == "high" or entry.get("state") in ("waiting", "blocked", "asking")


# --- Claude's transcript -------------------------------------------------------------


def transcript(cwd):
    """The newest Claude session file for cwd (Claude names the folder after the path)."""
    # ponytail: two Claudes in one folder share it; the newest file wins.
    folder = Path.home() / ".claude/projects" / re.sub(r"[^A-Za-z0-9]", "-", cwd)
    files = sorted(folder.glob("*.jsonl"), key=lambda f: f.stat().st_mtime) if folder.is_dir() else []
    return files[-1] if files else None


def tool_summary(name, args):
    for key in ("command", "file_path", "pattern", "url", "description", "prompt"):
        if isinstance(args.get(key), str):
            return "%s  %s" % (name, args[key].splitlines()[0] if args[key] else "")
    return name


def clock(ts):
    try:
        return datetime.fromisoformat(ts.replace("Z", "+00:00"))
    except (AttributeError, ValueError):
        return None


def parse(lines):
    """The session so far: model, context tokens, the last prompt and when, the last tool, a log."""
    s = {"model": None, "context": None, "asked": None, "asked_at": None, "now": None, "log": [], "retries": 0}

    def log(ts, text, colour=None):
        t = clock(ts)
        s["log"].append(((t.astimezone().strftime("%H:%M") if t else "     "), text, colour))

    for line in lines:
        try:
            r = json.loads(line)
        except ValueError:
            continue
        if not isinstance(r, dict):
            continue
        kind, msg, ts = r.get("type"), r.get("message") or {}, r.get("timestamp")
        if kind == "api-request":
            s["model"] = s["model"] or (r.get("params") or {}).get("model")
            s["retries"] += 1
        elif kind == "user":
            content = msg.get("content")
            text = content if isinstance(content, str) else " ".join(
                c.get("text", "") for c in content or [] if c.get("type") == "text")
            for c in content if isinstance(content, list) else []:
                if c.get("type") == "tool_result" and c.get("is_error"):
                    log(ts, "tool failed", RED)
            if text.strip() and not text.lstrip().startswith("<"):
                s.update(asked=text.strip(), asked_at=clock(ts), now=None, retries=0)
                log(ts, "you: " + text.strip().splitlines()[0])
        elif kind == "assistant":
            model = msg.get("model") or ""
            s["model"], s["retries"] = (s["model"] if model.startswith("<") else model or s["model"]), 0
            u = msg.get("usage") or {}
            if u:
                s["context"] = sum(u.get(k) or 0 for k in
                                   ("input_tokens", "cache_read_input_tokens", "cache_creation_input_tokens"))
            for c in msg.get("content") or []:
                if c.get("type") == "tool_use":
                    s["now"] = tool_summary(c.get("name", "tool"), c.get("input") or {})
                    log(ts, s["now"])
                elif c.get("type") == "text" and c.get("text", "").strip():
                    first = c["text"].strip().splitlines()[0]
                    log(ts, "says: " + first, RED if first.startswith("API Error") else None)
        elif kind == "system" and "error" in json.dumps(r).lower():
            log(ts, "error: " + str(r.get("content") or r.get("subtype") or "")[:80], RED)
    return s


def read_tail(path, size=2 << 20):
    with open(path, "rb") as f:
        f.seek(max(0, f.seek(0, 2) - size))
        return f.read().decode("utf-8", "replace").splitlines()


def model_name(model):
    if not model:
        return None
    model = model.removeprefix("protected.")
    m = re.fullmatch(r"claude-([a-z]+)-(\d+)(?:-(\d+))?(?:-\d{8})?", model)
    if m:
        return "%s %s%s" % (m[1].title(), m[2], "." + m[3] if m[3] else "")
    return model.replace("-", " ").removeprefix("Claude ")


def short(n):
    return "%.0fk" % (n / 1000) if n >= 1000 else str(n)


def elapsed(since):
    secs = int(time.time() - since.timestamp())
    return "%dm%02ds" % divmod(secs, 60) if secs < 3600 else "%dh%02dm" % (secs // 3600, secs % 3600 // 60)


def git_changes(cwd):
    def git(*args):
        r = subprocess.run(["git", "-C", cwd, *args], capture_output=True, text=True, timeout=5)
        return r.stdout if r.returncode == 0 else ""

    files = [l for l in git("status", "--porcelain").splitlines() if l.strip()]
    added = removed = 0
    for row in git("diff", "--numstat", "HEAD").splitlines():
        a, r, *_ = row.split("\t") + ["", ""]
        added, removed = added + (int(a) if a.isdigit() else 0), removed + (int(r) if r.isdigit() else 0)
    return files, added, removed


# --- drawing -------------------------------------------------------------------------


def draw(lines):
    """One write per frame, so a redraw never flickers."""
    w, h = shutil.get_terminal_size((60, 24))
    out = [(colour or "") + text[:w].ljust(w) + RESET for text, colour in lines[:h]]
    sys.stdout.write("\x1b[?25l\x1b[H" + "\r\n".join(out) + "\x1b[J")
    sys.stdout.flush()


def sidecar_frame(entry, s, changes):
    label, main, light = agent_style(entry)
    state = "needs you" if needs_you(entry) else entry.get("state") or "unknown"
    turn = " " + elapsed(s["asked_at"]) if state == "working" and s.get("asked_at") else ""
    home = str(Path.home())
    cwd = entry.get("cwd") or ""
    facts = [x for x in (model_name(s["model"]), s["context"] and "context " + short(s["context"]),
                         cwd.replace(home, "~", 1)) if x]
    lines = [(" %s · %s%s" % (label, state, turn), BOLD + fg(RED if state == "needs you" else main)),
             (" " + " · ".join(facts), DIM), ("", None)]

    def section(title, rows, colour=None):
        if rows:
            lines.append((" " + title, BOLD + fg(light)))
            lines.extend(("   " + text, colour) for text in rows)

    section("ASKED", [s["asked"].splitlines()[0]] if s["asked"] else [])
    now = s["now"] if state == "working" else None
    if state == "working" and s["retries"] > 1 and not now:
        now = "waiting on the AI service (%d tries)" % s["retries"]
    section("NOW", [now] if now else [], fg(YELLOW))
    if state == "needs you":
        section("NEEDS YOU", ["the agent is waiting for your answer in its pane"], fg(RED))
    files, added, removed = changes
    if files:
        lines.append((" CHANGES  %d file%s  +%d −%d" % (len(files), "" if len(files) == 1 else "s", added, removed),
                      BOLD + fg(light)))
        lines.extend(("   " + f, fg(GREEN)) for f in files[:8])
    if s["log"]:
        lines.append((" LOG", BOLD + fg(light)))
    for at, text, colour in s["log"][-8:]:
        lines.append(("   %s %s" % (at, text), fg(colour) if colour else DIM))
    return lines


CRABS = {  # 12 columns each
    "busy": [[r" (\/)  (\/) ", r"  \(°°)/    ", r"  /|  |\    "],
             [r" (/\)  (/\) ", r"  \(°°)/    ", r"   /|  |\   "]],
    "idle": [[r"  ,_    _,  ", r"  \(--)/ z  ", r"  /|  |\    "]],
    "alert": [[r" (\/)!!(\/) ", r"  \(OO)/    ", r"  /|  |\    "]],
}


def pond_frame(entries, tick):
    crabs = []
    for e in entries:
        label, main, light = agent_style(e)
        mood = "alert" if needs_you(e) else "busy" if e.get("state") == "working" else "idle"
        art = CRABS[mood][tick % len(CRABS[mood])]
        colour = fg(RED) if mood == "alert" else fg(main) if mood == "busy" else DIM + fg(light)
        name = Path(e.get("cwd") or "").name or e.get("terminal", "")
        crabs.append((colour, art + [label[:12].center(12), (e.get("state") or "")[:12].center(12), name[:12].center(12)]))
    width = max(1, shutil.get_terminal_size((80, 7))[0] // 14)
    lines = []
    for i in range(0, len(crabs), width):
        row = crabs[i:i + width]
        for n in range(6):
            lines.append(("".join(c + " " + art[n] + " " + RESET for c, art in row), None))
    return lines


# --- the three commands --------------------------------------------------------------


def ours():
    """Our own panes: phux reads "Claude" on a sidecar's screen and takes it for one."""
    try:
        return {p.read_text().strip() for p in STATE.glob("*-*")}
    except OSError:
        return set()


def coding(entry, skip=frozenset()):
    return entry is not None and agent_style(entry) is not None and entry.get("terminal") not in skip


def alive(path, entries):
    try:
        return path.read_text().strip() in {e.get("terminal") for e in entries}
    except OSError:
        return False


def spawn(target, split, ratio, cwd, *args):
    r = subprocess.run([PHUX, "spawn", "--target", target, "--split", split, "--ratio", str(ratio),
                        "-c", cwd, "--", sys.executable, SCRIPT, *args],
                       capture_output=True, text=True, timeout=10)
    return r.stdout.strip() if r.returncode == 0 else ""


def ensure():
    target = os.environ.get("PHUX_TERMINAL_ID", "")
    target = target if target.startswith("@") else "@" + target
    STATE.mkdir(parents=True, exist_ok=True)
    with open(STATE / "lock", "w") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)  # agent-state-changed fires often; open each pane once
        entries = phux_agents()
        entry = next((e for e in entries if e.get("terminal") == target), None)
        if not coding(entry, ours()):
            return
        cwd = entry.get("cwd") or str(Path.home())
        pond = STATE / ("pond-" + re.sub(r"\W", "_", entry.get("session", "")))
        if not alive(pond, entries):  # first: a strip under the agent, so the sidecar sits above it
            pond.write_text(spawn(target, "horizontal", 0.78, cwd, "pond", entry.get("session", "")))
        side = STATE / ("sidecar-" + target.lstrip("@"))
        if not alive(side, entries):
            side.write_text(spawn(target, "vertical", 0.6, cwd, "sidecar", target))


def run(frame_for, every=2.0):
    """Redraw until frame_for returns None three times in a row (its agent has gone)."""
    gone, tick = 0, 0
    try:
        while gone < 3:
            lines = frame_for(tick)
            gone = gone + 1 if lines is None else 0
            if lines is not None:
                draw(lines)
            tick += 1
            time.sleep(every if tick > 1 else 0.2)
    except KeyboardInterrupt:
        pass
    sys.stdout.write("\x1b[?25h")


def sidecar(target):
    def frame(_tick):
        entry = next((e for e in phux_agents() if e.get("terminal") == target), None)
        if not coding(entry):
            return None
        cwd = entry.get("cwd") or str(Path.home())
        path = transcript(cwd) if (entry["agent"].get("id") or "").startswith("claude") else None
        s = parse(read_tail(path)) if path else parse([])
        return sidecar_frame(entry, s, git_changes(cwd))

    run(frame)


def pond(session):
    def frame(tick):
        skip = ours()
        entries = [e for e in phux_agents() if e.get("session") == session and coding(e, skip)]
        return pond_frame(entries, tick) if entries else None

    run(frame, every=0.7)


if __name__ == "__main__":
    cmd, *rest = sys.argv[1:] or ["help"]
    if cmd == "ensure":
        ensure()
    elif cmd == "sidecar" and rest:
        sidecar(rest[0])
    elif cmd == "pond" and rest:
        pond(rest[0])
    else:
        sys.exit(__doc__)
