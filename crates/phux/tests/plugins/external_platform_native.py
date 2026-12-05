"""Real inactive native Rune windows; normal user dispatch, exact private server effects.

Requires a dev Rune binary built with --features native-qualification. No global
input, activation, OS clipboard writes, desktop capture, fake host or AX claims.
"""
import json
from pathlib import Path
import shutil

import external_platform_clients as clients
from external_platform_native_support import Native, leaves, near, read_json, replica_tree, root_ratio, server, text, tree
from external_platform_support import until

HERE = Path(__file__).resolve().parent
BEFORE = b"NATIVE_WATCHER_BEFORE"
AFTER = b"NATIVE_WATCHER_AFTER"
FINAL = b"NATIVE_WATCHER_FINAL"


def key(at, name, **modifiers):
    return {"t": at, "type": "key", "name": name, **modifiers}


def typing(at, value):
    return {"t": at, "type": "type", "text": value, "every": 0.01}


def watcher(private, binary):
    events = [{"t": 1, "focus": True}, typing(3, BEFORE.decode()), typing(65, AFTER.decode()), typing(105, FINAL.decode()),
              {"t": 106, "type": "mark", "name": "native-watcher-complete"}]
    captures = [("baseline", 2), ("portable", 16), ("before-topology", 57),
                ("after-topology", 82), ("final", 107)]
    return Native(private, binary, "native-b", events, captures, 110, position=(40, 80))


def workflow(private, binary, resources, report):
    events = read_json(HERE / "external_platform_native.json")
    captures = [("baseline", 2), ("overlay", 8), ("selection", 37.5),
                ("paste-field", 38.8), ("complete", 39.5), ("health", 45.5)]
    with Native(private, binary, "native-a", events, captures, 48) as client:
        record_check(report, "declared pane output/courier", clients.capture_panel,
                     private, resources, "native-a-panel")
        client.finish()
    return {name: read_json(private.output / "native-a" / (name + ".json")) for name, _ in captures}


def assert_once(logs, marker, target):
    counts = {pane: path.read_bytes().count(marker) for pane, path in logs.items()}
    assert counts == {pane: int(pane == target) for pane in logs}, (marker, target, counts)


def check_paste_result(receipt):
    result = receipt["paste_result"]
    assert result["status"] in ("success", "unknown_delivery"), result
    paste = next(item for item in receipt["effects"] if item["effect"]["effect"] == "paste")
    assert paste["result"] == result, paste
    if result["status"] == "unknown_delivery":
        assert paste["value"] is None, "unknown delivery must not become an invented pasted value"
    else:
        assert paste["value"]["kind"] == "pasted", paste
    return result


def check_workflow(private, logs, resources, documents):
    receipt = clients.complete_receipt(private)
    host_result = check_paste_result(receipt)
    (private.output / "paste-host-result.json").write_text(json.dumps(host_result, indent=2))
    clients.verify_reads(private, logs, receipt)
    captured, selected = receipt["captured"], receipt["selected"]
    assert captured != selected, receipt
    # These are independent sink observations, never a fabricated delivery receipt.
    assert_once(logs, clients.PASTE.encode(), captured)
    assert_once(logs, clients.FOCUS, selected)
    clients.retired_owned_processes(private, resources)
    until(lambda: Path(receipt["invocation_path"]).exists(), lambda exists: not exists,
          "completed native invocation courier retired after exact owned pane cleanup")
    clients.verify_picker_results(private, logs)
    clients.verify_negative(private, logs)
    settings = clients.preferences(private)
    assert settings.get("counts", {}).get("closed", 0) >= 2, settings
    assert "Close owned qualification pane" in text(documents["overlay"])
    return receipt


def check_selection(logs, documents):
    selection = documents["selection"]["client"]
    assert selection["selection"]["state"] == "text", "ordinary Select All did not select the native terminal"
    assert "CAPTURED-SCREEN-" in selection["selection"]["text"], selection
    # --window-script paste feeds Rune's focused editor. Terminal Cmd-V is a separate
    # OS clipboard-read path; terminal paste is qualified above via the real plugin effect.
    pasted = documents["paste-field"]
    assert pasted["focus_key"] == "palette-query", pasted["focus_key"]
    fields = [e for e in pasted["elements"] if e["key"] == "palette-query" and not e["exiting"]]
    assert len(fields) == 1 and fields[0]["text"] == "NATIVE_INTERNAL_PASTE", fields
    assert not clients.contains(logs, b"NATIVE_INTERNAL_PASTE"), "editor paste leaked into a terminal"


def check_health(documents):
    health = documents["health"]
    details = [e for e in health["elements"] if e["key"] == "extension-health-details" and not e["exiting"]]
    assert len(details) == 1 and details[0]["text"], "native health row detail was not reached by clicks"
    assert "com.phux.example." in details[0]["text"], details
    assert "Unknown" in text(health), "health must not fabricate unavailable package/server provenance"


def check_portable_geometry(documents, watching):
    before, resized = documents["baseline"], documents["overlay"]
    original = root_ratio(replica_tree(before))
    assert not near(root_ratio(tree(before)), root_ratio(tree(resized))), \
        "portable resize never changed the invoking native client's real layout"
    assert near(root_ratio(replica_tree(resized)), original), "portable ratio leaked into stored arrangement"
    assert near(root_ratio(tree(watching)), original), "portable resize changed watching native client's ratio"
    assert near(root_ratio(replica_tree(watching)), original), "portable resize changed watching replica"


def geometry(private, binary, baseline):
    split = tree(baseline)["split"]
    horizontal = split["dir"] == "horizontal"
    drag = {"t": 3, "type": "drag", "key": "divider-[]", "dur": 0.5,
            "dx": 90 if horizontal else 0, "dy": 0 if horizontal else 70}
    events = [{"t": 1, "focus": True}, drag, key(7, "d", cmd=True),
              {"t": 21, "type": "mark", "name": "native-geometry-complete"}]
    captures = [("baseline", 2), ("dragged", 5), ("topology", 11), ("resized", 16), ("restored", 20)]
    with Native(private, binary, "native-geometry", events, captures, 23,
                resizes=[(14, [900, 600]), (18, [1100, 720])]) as client:
        client.finish()
    return {name: read_json(private.output / "native-geometry" / (name + ".json")) for name, _ in captures}


def check_geometry(documents, watching):
    before, dragged, topology = (documents[name] for name in ("baseline", "dragged", "topology"))
    original = root_ratio(replica_tree(before))
    local = root_ratio(tree(dragged))
    assert not near(local, root_ratio(tree(before))), "native mouse divider drag did not move real pane geometry"
    assert near(root_ratio(replica_tree(dragged)), original), "native divider ratio leaked before topology write"
    assert len(leaves(tree(topology))) == len(leaves(tree(before))) + 1, \
        "ordinary native split did not publish shared topology"
    assert near(root_ratio(replica_tree(topology)), original), "native topology write serialized a private ratio"
    # ClientGeometry invalidates the entire old topology witness on a structural fold
    # (client-core/layout/geometry.rs::reconcile). Do not resurrect that retired override.
    assert tree(topology) == replica_tree(topology), "retired topology retained private geometry"
    assert len(leaves(tree(watching))) == len(leaves(tree(topology))), "watching native client missed shared topology"
    assert tree(watching) == replica_tree(topology), "watching native client inherited private geometry"


def check_window_resize(documents):
    sizes = {name: read_json_from_placement(documents[name]) for name in ("baseline", "resized", "restored")}
    assert sizes["resized"] == (900, 600), sizes
    assert sizes["restored"] == sizes["baseline"] == (1100, 720), sizes
    assert documents["resized"]["client"]["areas"] != documents["topology"]["client"]["areas"], \
        "native OS window resize did not reflow the live terminal areas"


def read_json_from_placement(document):
    placement = document["placement"]
    return tuple(round(axis / placement["scale"]) for axis in placement["content_size"])


def check_watcher(logs, baseline, documents):
    assert_once(logs, AFTER, baseline[0])
    assert_once(logs, FINAL, baseline[0])
    keyboard = documents["baseline"]["client"]["keyboard"]
    for name in ("portable", "before-topology", "after-topology", "final"):
        assert documents[name]["client"]["keyboard"] == keyboard, (name, documents[name]["client"])


def record_check(report, name, function, *arguments):
    try:
        function(*arguments)
        report["passed"].append(name)
    except (AssertionError, KeyError, TypeError, ValueError) as error:
        report["failures"].append({"phase": name, "error": str(error)})


def native_bindings():
    # Rune deliberately has its own native user bindings, not the TUI global table.
    # Function keys are terminal input in Rune's existing chord mapper. Use supported
    # explicit character chords instead; this is ordinary config, not an admission bypass.
    bindings = [("cmd+alt+6", clients.SIDECAR, "probe"), ("cmd+alt+7", clients.SIDECAR, "context"),
                ("cmd+alt+8", clients.PICKER, "file"), ("cmd+alt+9", clients.PICKER, "link"),
                ("cmd+alt+0", clients.PICKER, "project"), ("cmd+alt+u", clients.SIDECAR, "negative")]
    lines = ["\n[rune]\ncopy-on-select = false\n[rune.keys]\n"]
    for chord, plugin, action in bindings:
        target = "plugin:" + json.dumps([plugin, action])
        lines.append(json.dumps(chord) + " = " + json.dumps(target) + "\n")
    return "".join(lines)


def run(private, binary):
    clients.prepare(private)
    config = Path(private.env["XDG_CONFIG_HOME"]) / "phux" / "config.toml"
    with config.open("a") as stream:
        stream.write(native_bindings())
    report = {"passed": [], "failures": [], "native_window_qualified": False,
              "os_input_clipboard_ax_transport_tested": False,
              "runtime_focus_scripted_not_os_activation": True}
    try:
        run_clients(private, binary, report)
    except Exception as error:
        report["failures"].append({"phase": "native process/evidence", "error": str(error)})
        raise
    finally:
        (private.output / "native-report.json").write_text(json.dumps(report, indent=2))
    assert not report["failures"], report["failures"]
    report["native_window_qualified"] = True
    (private.output / "native-report.json").write_text(json.dumps(report, indent=2))


def run_clients(private, binary, report):
    with server(private):
        logs = clients.fixtures(private)
        resources = clients.running_resources(private)
        try:
            run_windows(private, binary, report, logs, resources)
        finally:
            for pane, path in logs.items():
                shutil.copyfile(path, private.output / (pane[1:] + ".input"))


def run_windows(private, binary, report, logs, resources):
    with watcher(private, binary) as watching:
        baseline = until(lambda: clients.contains(logs, BEFORE), lambda ids: len(ids) == 1,
                         "native B typed its independent initial marker")
        assert_once(logs, BEFORE, baseline[0])
        documents = workflow(private, binary, resources, report)
        record_check(report, "native picker/read/paste/declared-pane lifecycle", check_workflow,
                     private, logs, resources, documents)
        record_check(report, "native terminal selection and editor paste routing", check_selection, logs, documents)
        record_check(report, "native health detail clicks", check_health, documents)
        record_check(report, "portable resize isolation", check_portable_geometry,
                     documents, watching.snapshot("portable"))
        geometry_documents = geometry(private, binary, documents["baseline"])
        watching.finish()
        b = {name: read_json(watching.directory / (name + ".json")) for name in watching.snapshots}
        record_check(report, "native divider and later shared topology isolation", check_geometry,
                     geometry_documents, b["after-topology"])
        record_check(report, "actual native OS window resize", check_window_resize, geometry_documents)
        record_check(report, "native watching-client focus and input", check_watcher, logs, baseline, b)
