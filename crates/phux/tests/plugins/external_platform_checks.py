"""Shared qualification witnesses: host receipts and independent sink evidence.

No adapter effects originate here. The public names are re-exported by clients
for the native observer; a sink observation never upgrades a host result.
"""
import json
from pathlib import Path
import shlex
import shutil
from external_platform_support import until

SIDECAR = "com.phux.example.agent-sidecar"
PICKER = "com.phux.example.external-picker"
PASTE = "PORTABLE_PASTE"
FOCUS = b"CLIENT_FOCUS_MARKER"
WATCH_BEFORE = b"WATCHER_BEFORE"
WATCH_AFTER = b"WATCHER_AFTER"


def contains(logs, marker):
    return [pane for pane, path in logs.items() if marker in path.read_bytes()]


def running_resources(private):
    inventory = private.json("ls", "--json")
    return {item["id"] for item in inventory["resources"] if item["lifecycle"] == "running"}


def retired_owned_processes(private, baseline):
    until(lambda: running_resources(private), lambda current: current <= baseline,
          "owned pane processes retired without killing unrelated resources")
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
    result = receipt["paste_result"]
    assert_delivery(result)
    verify_reads(private, logs, receipt)
    until(lambda: contains(logs, PASTE.encode()), lambda value: value == [captured],
          "paste reaches original captured execution after local focus changed")
    until(lambda: contains(logs, FOCUS), lambda value: value == [selected],
          "invoking client's focus selects the requested other pane")
    watcher.send(WATCH_AFTER)
    until(lambda: contains(logs, WATCH_AFTER), lambda value: value == baseline,
          "watcher's independent local focus unchanged")
    if "tui_sink_before" in receipt:
        expected = {pane: bytes.fromhex(receipt["tui_sink_before"][path.name]) for pane, path in logs.items()}
        expected[captured] += shlex.quote(PASTE).encode()
        expected[selected] += FOCUS
        expected[baseline[0]] += WATCH_AFTER
        until(lambda: {pane: path.read_bytes() for pane, path in logs.items()}, lambda value: value == expected,
              "exact TUI sink streams: one original-target paste, local focus and watcher input only")
    for pane, path in logs.items():
        data = path.read_bytes()
        assert data.count(shlex.quote(PASTE).encode()) == int(pane == captured), "paste repeated or wrong sink"
        shutil.copyfile(path, private.output / (pane[1:] + ".input"))
    (private.output / "sink-observation.json").write_text(json.dumps({"host_paste_result": result,
        "captured": captured, "selected": selected, "paste_copies": 1,
        "evidence": "independent sink bytes, not a host delivery acknowledgement"}, indent=2))


def verify_reads(private, logs, receipt):
    values = {item["effect"]["effect"]: item["value"] for item in receipt["effects"]}
    name = logs[receipt["captured"]].stem
    other = logs[receipt["selected"]].stem
    screen = values["read_screen"]
    assert type(screen["truncated"]) is bool, screen
    assert "CAPTURED-SCREEN-" + name.upper() in screen["text"], screen
    assert "CAPTURED-SCREEN-" + other.upper() not in screen["text"], screen
    paths = values["list_paths"]
    assert type(paths["truncated"]) is bool, paths
    expected = str(private.root / (name + "-cwd") / "picked 'file.txt")
    assert expected in paths["paths"], "path search used later focus or an unrelated cwd: " + repr(paths)


def new_opened_receipt(value, previous):
    if value.get("pid") == previous:
        return False
    if value.get("error"):
        raise AssertionError(value)
    return any(item["effect"]["effect"] == "open_pane" for item in value.get("effects", []))


def capture_panel(private, baseline, stem):
    panes = until(lambda: running_resources(private) - baseline, lambda value: len(value) == 1,
                  "one invocation-owned panel process")
    pane = next(iter(panes))
    captured = private.receipt()["captured"]
    document = until(lambda: private.json("snapshot", pane, "--json"),
                     lambda value: "Captured session agents" in "\n".join(value["lines"]),
                     "real declared panel rendered its invocation courier")
    text = "\n".join(document["lines"])
    assert "Session: work" in text and "Captured pane: " + captured in text, text
    assert "PROOF-SEED" in text and "PROOF-PEER" in text, text
    (private.output / (stem + ".json")).write_text(json.dumps(document, indent=2))
    (private.output / (stem + ".txt")).write_text(text)


def input_deltas(logs, before):
    deltas = {pane: path.read_bytes()[before[pane]:] for pane, path in logs.items()}
    return {pane: data for pane, data in deltas.items() if data}


def picker_state(private):
    try:
        return json.loads((private.plugin_state(PICKER) / "preferences.json").read_text())
    except (AssertionError, FileNotFoundError):
        return {}


def assert_delivery(result):
    assert result["status"] in ("success", "unknown_delivery"), result
    if result["status"] == "success":
        assert result["value"] == {"kind": "pasted"}, result
    else:
        assert isinstance(result["reason"], str) and "value" not in result, result


def picker_payloads(private):
    return {"file": shlex.quote(str(private.root / "seed-cwd" / "picked 'file.txt")).encode(),
            "link": b"https://captured.invalid/SEED",
            "project": shlex.quote(str(private.root / "seed-cwd")).encode()}


def verify_picker_receipts(private, logs, settings):
    entries = settings["deliveries"]
    assert [entry["mode"] for entry in entries] == ["file", "link", "project"], entries
    assert len({entry["invocation"] for entry in entries}) == 3, "duplicate/retried invocation"
    seed = next(pane for pane, path in logs.items() if path.stem == "seed")
    payloads = picker_payloads(private)
    for entry in entries:
        assert_delivery(entry["result"])
        assert entry["text"].encode() == payloads[entry["mode"]], entry
        assert entry["target"]["resource_handle"] == seed, entry
    acknowledged = sum(entry["result"]["status"] == "success" for entry in entries)
    counts = settings["counts"]
    assert counts["invoked"] == counts["attempted"] == 3, counts
    assert counts.get("pasted", 0) == acknowledged, counts
    assert counts.get("unknown", 0) == 3 - acknowledged, counts
    assert counts.get("failed", 0) == 0, counts
    return entries, seed, payloads


def verify_picker_results(private, logs):
    settings = until(lambda: picker_state(private), lambda value: len(value.get("deliveries", [])) >= 3,
                     "three typed picker delivery outcomes")
    entries, seed, payloads = verify_picker_receipts(private, logs, settings)
    combined = b"".join(payloads[entry["mode"]] for entry in entries)
    data = logs[seed].read_bytes()
    assert data.count(combined) == 1, "three picker payloads must arrive once, ordered and unchanged"
    for payload in payloads.values():
        assert data.count(payload) == combined.count(payload), "missing/duplicate picker bytes"
        assert contains(logs, payload) == [seed], "picker bytes reached another execution"
    (private.output / "picker-delivery.json").write_text(json.dumps({"deliveries": entries,
        "counts": settings["counts"], "sink": seed, "exact_once": True,
        "evidence": "host result preserved; independent sink observation is not an ACK"}, indent=2))


def negative_receipt(private):
    try:
        return json.loads((private.plugin_state(SIDECAR) / "negative.json").read_text())
    except (AssertionError, FileNotFoundError):
        return {}


def verify_negative(private, logs):
    value = until(lambda: negative_receipt(private),
                  lambda row: row.get("status", "pending") != "pending", "multiline input negative receipt")
    assert value["status"] in ("cancelled", "refused", "unsupported"), value
    assert not contains(logs, b"MULTILINE_MUST_NOT_ARRIVE"), "untrusted multiline reached an execution"
    assert not contains(logs, b"SECOND_LINE_MUST_NOT_ARRIVE"), "second input line reached an execution"
    (private.output / "multiline-negative.json").write_text(json.dumps(value, indent=2))
