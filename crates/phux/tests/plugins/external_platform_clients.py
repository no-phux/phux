"""Real clients against a private server; typed receipts plus observed PTY input."""
import json
from pathlib import Path
import shutil
import shlex
import subprocess
from external_platform_support import Terminal, stop, until
from external_platform_checks import (
    SIDECAR, PICKER, PASTE, FOCUS, WATCH_BEFORE, WATCH_AFTER,
    contains, running_resources, retired_owned_processes, preferences, complete_receipt,
    verify_input, verify_reads, new_opened_receipt, capture_panel, input_deltas,
    verify_picker_results, negative_receipt, verify_negative, picker_state,
)

HERE = Path(__file__).resolve().parent


def prepare(private):
    package = private.sources["agent-sidecar"]
    for name in ("probe", "fault", "negative"):
        shutil.copyfile(HERE / ("external_platform_" + name + ".py"), package / (name + ".py"))
    caps = ["panes.read", "paths.read", "client.pick", "client.input", "panes.focus", "panes.resize",
            "panes.open", "panes.close", "panes.paste", "client.notify"]
    with (package / "phux-plugin.toml").open("a") as manifest:
        manifest.write('\n[[actions]]\nid = "probe"\ntitle = "Portable qualification probe"\n'
                       'command = ["python3", "probe.py"]\nprotocol = "stdio-v1"\n'
                       'capabilities = ' + json.dumps(caps) + '\n')
        manifest.write('\n[[actions]]\nid = "negative"\ntitle = "Untrusted multiline qualification"\n'
                       'command = ["python3", "negative.py"]\nprotocol = "stdio-v1"\n'
                       'capabilities = ["panes.read", "panes.paste"]\n')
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
                     '"F8" = { action = "plugin-action", plugin = "' + PICKER + '", id = "file" }\n'
                     '"F9" = { action = "plugin-action", plugin = "' + PICKER + '", id = "link" }\n'
                     '"F10" = { action = "plugin-action", plugin = "' + PICKER + '", id = "project" }\n'
                     '"F11" = { action = "plugin-action", plugin = "' + SIDECAR + '", id = "negative" }\n')


def fixtures(private):
    sink = private.root / "sink.py"
    sink.write_text(
        "import os,sys,tty\n"
        "tty.setraw(0)\n"
        "print('\\x1b]2;PROOF-'+sys.argv[2]+'\\x07READY-'+sys.argv[2], end='\\r\\n', flush=True)\n"
        "print('CAPTURED-SCREEN-'+sys.argv[2], end='\\r\\n', flush=True)\n"
        "print('https://captured.invalid/'+sys.argv[2], end='\\r\\n', flush=True)\n"
        "with open(sys.argv[1], 'ab', buffering=0) as log:\n"
        " while True:\n"
        "  data=os.read(0,4096)\n"
        "  if not data: break\n"
        "  log.write(data)\n"
    )
    for name in ("seed", "peer"):
        directory = private.root / (name + "-cwd")
        directory.mkdir()
        (directory / "picked 'file.txt").write_text("qualification " + name + "\n")
    seed = private.json("new", "--json", "-s", "work", "--cwd", private.root / "seed-cwd", "--", "python3", "-u",
                        sink, private.root / "seed.input", "SEED")["terminal_id"]
    peer = private.json("spawn", "--json", "--target", "@" + str(seed), "--split", "vertical",
                        "--cwd", private.root / "peer-cwd", "--", "python3", "-u", sink,
                        private.root / "peer.input", "PEER")["terminal_id"]
    logs = {"@" + str(seed): private.root / "seed.input", "@" + str(peer): private.root / "peer.input"}
    until(lambda: all(path.exists() for path in logs.values()), bool, "both fixture executions ready")
    return logs


def begin_watcher(private, watcher, logs):
    watcher.wait("READY-")
    watcher.send(WATCH_BEFORE)
    return until(lambda: contains(logs, WATCH_BEFORE), lambda value: len(value) == 1,
                 "watcher's initial local focus")


def tui_probe(private, client, resources):
    # First exercise user cancellation, then perform the same action to completion.
    client.send(b"\x1b[17~")  # F6, explicit plugin-qualified user binding
    client.wait("Qualification input")
    client.send(b"\x1b")
    retired = until(private.receipt, lambda value: "cancelled" in value.get("error", ""), "input cancellation")
    before = {name: (private.root / name).read_bytes().hex() for name in ("seed.input", "peer.input")}
    client.send(b"\x1b[17~")
    until(private.receipt, lambda row: row.get("pid") not in (None, retired["pid"]), "fresh probe capture")
    client.wait("Qualification input")
    client.send(PASTE.encode() + b"\r")
    client.wait("Qualification focus")
    client.send(b"FOCUS-OTHER")
    client.send(b"\r")
    client.wait("Close owned qualification pane")
    capture_panel(private, resources, "tui-panel")
    client.send(b"\r")
    receipt = complete_receipt(private)
    receipt["tui_sink_before"] = before
    client.send(FOCUS)
    return receipt


def tui_sidecar(private, client):
    client.send(b"\x1b[18~")  # F7
    client.wait("Set persistent agent filter")
    client.send(b"PROOF-SEED")
    client.send(b"\r")
    until(lambda: preferences(private), lambda value: value.get("counts", {}).get("closed", 0) >= 1,
          "real sidecar action by key closed its owned pane")
    client.send(b"\x01 ")  # Default TUI prefix + Space palette.
    client.wait("Commands")  # The requested action may initially be offscreen.
    client.send(b"Session agent context")
    client.send(b"\r")
    until(lambda: preferences(private), lambda value: value.get("counts", {}).get("opened", 0) >= 2,
          "real sidecar action by palette")
    client.wait("Set persistent agent filter")
    client.send(b"Close context")
    client.send(b"\r")
    until(lambda: preferences(private), lambda value: value.get("counts", {}).get("closed", 0) >= 2,
          "real sidecar action by palette closed its owned pane")


def tui_picker(private, client, logs):
    before = {pane: path.stat().st_size for pane, path in logs.items()}
    seed = next(pane for pane, path in logs.items() if path.stem == "seed")
    client.send(b"\x1b[19~")  # F8
    client.wait("Search file paths")
    client.send(b"picked\r")
    client.wait("Pick file")
    client.send(b"Refine query\r")
    client.wait("Search file paths")
    client.send(b"\r")
    client.wait("Pick file")
    client.send(b"picked 'file.txt")
    client.send(b"\r")
    expected = str(private.root / "seed-cwd" / "picked 'file.txt")
    until(lambda: input_deltas(logs, before), lambda value: value == {seed: shlex.quote(expected).encode()},
          "real file picker pasted the exact shell-quoted path only to captured seed")
    (private.output / "picker-path.txt").write_text(expected)
    tui_picker_variants(private, client, logs)
    verify_picker_results(private, logs)


def tui_picker_variants(private, client, logs):
    seed = next(pane for pane, path in logs.items() if path.stem == "seed")
    before = {pane: path.stat().st_size for pane, path in logs.items()}
    client.send(b"\x1b[20~")  # F9: screen links, no title-only fallback.
    client.wait("Pick link")
    client.send(b"captured.invalid\r")
    until(lambda: input_deltas(logs, before), lambda value: value == {seed: b"https://captured.invalid/SEED"},
          "captured-screen link selection pasted")
    before = {pane: path.stat().st_size for pane, path in logs.items()}
    client.send(b"\x1b[21~")  # F10: containing directories of scoped path hits.
    client.wait("Search project paths")
    client.send(b"\r")  # Accept the persisted 'picked' query, do not append to it.
    client.wait("Pick project")
    client.send(b"seed-cwd\r")
    expected = shlex.quote(str(private.root / "seed-cwd")).encode()
    until(lambda: input_deltas(logs, before), lambda value: value == {seed: expected},
          "captured-host containing directory selection pasted")


def tui_negative(private, client, logs):
    client.send(b"\x1b[23~")  # F11; cancel ordinary input confirmation if offered.
    until(lambda: negative_receipt(private), lambda value: value.get("requested"), "multiline effect requested")
    client.send(b"\x1b")
    verify_negative(private, logs)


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
    until(lambda: Path(pending["invocation_path"]).exists(), lambda exists: not exists,
          "disable removes only the retired invocation courier after pane retirement")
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
            receipt = tui_probe(private, client, resources)
            verify_input(private, logs, watcher, baseline, receipt)
            retired_owned_processes(private, resources)
            tui_sidecar(private, client)
            retired_owned_processes(private, resources)
            tui_picker(private, client, logs)
            tui_negative(private, client, logs)
            tui_retirement(private, client)


def rune_launch(private, binary, fixture, stem, at, resources):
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
    previous = private.receipt().get("pid")
    with (private.output / (stem + ".log")).open("wb") as log:
        child = subprocess.Popen(command, env=private.env, cwd=private.root, stdout=log, stderr=log)
        try:
            until(private.receipt, lambda value: new_opened_receipt(value, previous), "new Rune owned pane")
            capture_panel(private, resources, stem + "-panel")
            assert child.wait(timeout=at + 40) == 0, command
        finally:
            stop(child)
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
            tree = rune_launch(private, binary, "external_platform_rune.json", "rune-overlay", 8, resources)
            assert "Close owned qualification pane" in tree, "owned overlay/picker was not drawn"
            # The first rendered client exits with an open owned pane. Its session
            # must retire; the second starts a fresh capture, never resumes that child.
            assert not private.receipt().get("completed"), "overlay frame should precede completion"
            retired_owned_processes(private, resources)
            rune_launch(private, binary, "external_platform_rune.json", "rune-complete", 40, resources)
            receipt = complete_receipt(private)
            verify_input(private, logs, watcher, baseline, receipt)
            retired_owned_processes(private, resources)
            settings = preferences(private)
            assert settings.get("counts", {}).get("opened", 0) >= 2, settings
            assert settings.get("counts", {}).get("focused", 0) >= 1, settings
            assert settings.get("counts", {}).get("closed", 0) >= 2, settings
            verify_picker_results(private, logs)
            verify_negative(private, logs)


def headless_refusals(private):
    """No invoking adapter means no stdio-v1 execution, even for fault fixtures.

    Actual framing/process faults are covered by the shared runtime tests;
    these CLI calls must not invent an invoking client to reach them.
    """
    for mode in ("malformed", "oversized", "duplicate", "death", "wait"):
        result = private.run("config", "run", SIDECAR, "fault-" + mode, "--json", "--timeout", "1", success=False)
        combined = result.stdout + result.stderr
        error = json.loads(combined)
        assert error["error"]["code"] == "format_unsupported", error
        assert '"outcome"' not in combined, combined
