"""Real clients against a private server; typed receipts plus observed PTY input."""
import json
from pathlib import Path
import shutil
import subprocess
from external_platform_support import Terminal, until

SIDECAR = "com.phux.example.agent-sidecar"
PICKER = "com.phux.example.external-picker"
HERE = Path(__file__).resolve().parent
PASTE = "PORTABLE_PASTE"
FOCUS = b"CLIENT_FOCUS_MARKER"
WATCH_BEFORE = b"WATCHER_BEFORE"
WATCH_AFTER = b"WATCHER_AFTER"


def prepare(private):
    package = private.sources["agent-sidecar"]
    for name in ("probe", "fault"):
        shutil.copyfile(HERE / ("external_platform_" + name + ".py"), package / (name + ".py"))
    caps = ["panes.read", "client.pick", "client.input", "panes.focus", "panes.resize",
            "panes.open", "panes.close", "panes.paste", "client.notify"]
    with (package / "phux-plugin.toml").open("a") as manifest:
        manifest.write('\n[[actions]]\nid = "probe"\ntitle = "Portable qualification probe"\n'
                       'command = ["python3", "probe.py"]\nprotocol = "stdio-v1"\n'
                       'capabilities = ' + json.dumps(caps) + '\n')
        for mode in ("malformed", "oversized", "duplicate", "death", "wait"):
            manifest.write('\n[[actions]]\nid = "fault-' + mode + '"\ntitle = "Fault ' + mode + '"\n'
                           'command = ["python3", "fault.py", "' + mode + '"]\n'
                           'protocol = "stdio-v1"\ncapabilities = ["panes.read"]\n')
    private.install()
    config = Path(private.env["XDG_CONFIG_HOME"]) / "phux" / "config.toml"
    with config.open("a") as output:
        output.write('\n[keybindings.global]\n'
                     '"F6" = { action = "plugin-action", plugin = "' + SIDECAR + '", id = "probe" }\n'
                     '"F7" = { action = "plugin-action", plugin = "' + SIDECAR + '", id = "context" }\n'
                     '"F8" = { action = "plugin-action", plugin = "' + PICKER + '", id = "file" }\n')


def fixtures(private):
    sink = private.root / "sink.py"
    sink.write_text(
        "import os,sys,tty\n"
        "tty.setraw(0)\n"
        "print('\\x1b]2;PROOF-'+sys.argv[2]+'\\x07READY-'+sys.argv[2], flush=True)\n"
        "with open(sys.argv[1], 'ab', buffering=0) as log:\n"
        " while True:\n"
        "  data=os.read(0,4096)\n"
        "  if not data: break\n"
        "  log.write(data)\n"
    )
    picked = private.root / "picked 'file.txt"
    picked.write_text("qualification file\n")
    seed = private.json("new", "--json", "-s", "work", "--cwd", private.root, "--", "python3", "-u",
                        sink, private.root / "seed.input", "SEED")["terminal_id"]
    peer = private.json("spawn", "--json", "--target", "@" + str(seed), "--split", "vertical",
                        "--cwd", private.root, "--", "python3", "-u", sink,
                        private.root / "peer.input", "PEER")["terminal_id"]
    logs = {"@" + str(seed): private.root / "seed.input", "@" + str(peer): private.root / "peer.input"}
    until(lambda: all(path.exists() for path in logs.values()), bool, "both fixture executions ready")
    return logs


def contains(logs, marker):
    return [pane for pane, path in logs.items() if marker in path.read_bytes()]


def running_resources(private):
    inventory = private.json("ls", "--json")
    return {item["id"] for item in inventory["resources"] if item["lifecycle"] == "running"}


def retired_owned_processes(private, baseline):
    until(lambda: running_resources(private), lambda current: current <= baseline,
          "owned pane processes retired without killing unrelated resources")
    # Original sink processes must still be addressable and running.
    assert baseline <= running_resources(private), "qualification lost an unrelated execution"


def preferences(private):
    try:
        return json.loads((private.plugin_state(SIDECAR) / "preferences.json").read_text())
    except (AssertionError, FileNotFoundError):
        return {}


def complete_receipt(private):
    receipt = until(private.receipt, lambda value: value.get("completed") or value.get("error"),
                    "typed qualification effect completion")
    assert receipt.get("completed"), receipt
    (private.output / "effects.json").write_text(json.dumps(receipt, indent=2))
    return receipt


def verify_input(private, logs, watcher, baseline, receipt):
    captured, selected = receipt["captured"], receipt["selected"]
    assert captured != selected, receipt
    until(lambda: contains(logs, PASTE.encode()), lambda value: value == [captured],
          "paste reaches original captured execution after local focus changed")
    until(lambda: contains(logs, FOCUS), lambda value: value == [selected],
          "invoking client's focus selects the requested other pane")
    watcher.send(WATCH_AFTER)
    until(lambda: contains(logs, WATCH_AFTER), lambda value: value == baseline,
          "watcher's independent local focus unchanged")
    for pane, path in logs.items():
        shutil.copyfile(path, private.output / (pane[1:] + ".input"))


def begin_watcher(private, watcher, logs):
    watcher.wait("READY-")
    watcher.send(WATCH_BEFORE)
    return until(lambda: contains(logs, WATCH_BEFORE), lambda value: len(value) == 1,
                 "watcher's initial local focus")


def tui_probe(private, client):
    # First exercise user cancellation, then perform the same action to completion.
    client.send(b"\x1b[17~")  # F6, explicit plugin-qualified user binding
    client.wait("Qualification input")
    client.send(b"\x1b")
    until(private.receipt, lambda value: "cancelled" in value.get("error", ""), "input cancellation")
    client.send(b"\x1b[17~")
    client.wait("Qualification input")
    client.send(PASTE.encode() + b"\r")
    client.wait("Qualification focus")
    client.send(b"FOCUS-OTHER")
    client.send(b"\r")
    client.wait("Close owned qualification pane")
    client.send(b"\r")
    receipt = complete_receipt(private)
    client.send(FOCUS)
    return receipt


def tui_sidecar(private, client):
    client.send(b"\x1b[18~")  # F7
    client.wait("Session agent context")
    client.send(b"PROOF-SEED")
    client.send(b"\r")
    until(lambda: preferences(private), lambda value: value.get("counts", {}).get("closed", 0) >= 1,
          "real sidecar action by key closed its owned pane")
    client.send(b"\x01 ")  # Default TUI prefix + Space palette.
    client.wait("Portable qualification probe")
    client.send(b"Session agent context")
    client.send(b"\r")
    until(lambda: preferences(private), lambda value: value.get("counts", {}).get("opened", 0) >= 2,
          "real sidecar action by palette")
    client.send(b"Close context")
    client.send(b"\r")
    until(lambda: preferences(private), lambda value: value.get("counts", {}).get("closed", 0) >= 2,
          "real sidecar action by palette closed its owned pane")


def tui_picker(private, client, logs):
    client.send(b"\x1b[19~")  # F8
    client.wait("Pick file")
    client.send(b"picked 'file.txt")
    client.send(b"\r")
    expected = str(private.root / "picked 'file.txt").encode()
    # Shell quoting inserts quote escapes, so use the unambiguous filename suffix.
    until(lambda: contains(logs, b"file.txt"), lambda value: len(value) == 1, "real picker paste by key")
    (private.output / "picker-path.txt").write_bytes(expected)


def tui_retirement(private, client):
    client.send(b"\x1b[17~")
    client.wait("Qualification input")
    pending = private.receipt()
    assert len(pending.get("effects", [])) == 1, pending
    private.run("plugin", "disable", SIDECAR, "--json")
    private.run("config", "reload")
    pid = pending["pid"]
    until(lambda: subprocess.run(["ps", "-p", str(pid), "-o", "stat="], capture_output=True,
                                  text=True, timeout=5).stdout.strip(),
          lambda value: not value, "disable reaps the invocation child")
    # A later enable is a new generation, not permission for the retired continuation.
    private.run("plugin", "enable", SIDECAR, "--json")
    private.run("config", "reload")
    current = private.receipt()
    assert not current.get("completed"), current
    assert not any(item["effect"]["effect"] == "paste" for item in current.get("effects", [])), current


def tui(private):
    prepare(private)
    with private.server():
        logs = fixtures(private)
        with Terminal(private, "watcher") as watcher, Terminal(private, "tui") as client:
            baseline = begin_watcher(private, watcher, logs)
            client.wait("READY-")
            resources = running_resources(private)
            receipt = tui_probe(private, client)
            verify_input(private, logs, watcher, baseline, receipt)
            retired_owned_processes(private, resources)
            tui_sidecar(private, client)
            retired_owned_processes(private, resources)
            tui_picker(private, client, logs)
            tui_retirement(private, client)


def rune_launch(private, binary, fixture, stem, at):
    script = private.output / (stem + "-script.json")
    events = json.loads((HERE / fixture).read_text())
    if at == 8:
        events[1]["text"] = "OVERLAY_PASTE"
    script.write_text(json.dumps(events, indent=2))
    tree = private.output / (stem + ".json")
    snap = private.output / (stem + ".png")
    command = [str(binary), "--socket", str(private.route), "--session", "work", "--realtime",
               "--script", str(script), "--tree", str(tree), "--snap", str(snap), "--at", str(at),
               "--size", "1100x720"]
    with (private.output / (stem + ".log")).open("wb") as log:
        result = subprocess.run(command, env=private.env, cwd=private.root, stdout=log, stderr=log, timeout=at + 40)
    assert result.returncode == 0, command
    assert snap.stat().st_size > 0, "Rune produced no rendered frame"
    document = tree.read_text()
    assert "accessibility" in document, "Rune tree has no accessibility evidence"
    return document


def rune(private, binary):
    prepare(private)
    with private.server():
        logs = fixtures(private)
        with Terminal(private, "rune-watcher") as watcher:
            baseline = begin_watcher(private, watcher, logs)
            resources = running_resources(private)
            tree = rune_launch(private, binary, "external_platform_rune.json", "rune-overlay", 8)
            assert "Close owned qualification pane" in tree, "owned overlay/picker was not drawn"
            # The first rendered client exits with an open owned pane. Its session
            # must retire; the second starts a fresh capture, never resumes that child.
            assert not private.receipt().get("completed"), "overlay frame should precede completion"
            retired_owned_processes(private, resources)
            rune_launch(private, binary, "external_platform_rune.json", "rune-complete", 26)
            receipt = complete_receipt(private)
            verify_input(private, logs, watcher, baseline, receipt)
            retired_owned_processes(private, resources)
            settings = preferences(private)
            assert settings.get("counts", {}).get("opened", 0) >= 2, settings
            assert settings.get("counts", {}).get("focused", 0) >= 1, settings
            assert settings.get("counts", {}).get("closed", 0) >= 2, settings
            assert contains(logs, b"file.txt"), "Rune picker never delivered its quoted selection"


def runtime_faults(private):
    for mode in ("malformed", "oversized", "duplicate", "death", "wait"):
        result = private.run("config", "run", SIDECAR, "fault-" + mode, "--json", "--timeout", "1", success=False)
        combined = result.stdout + result.stderr
        assert '"outcome"' in combined, combined
        assert '"completed"' not in combined.lower(), combined
