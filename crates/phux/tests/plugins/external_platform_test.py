"""Execute copied qualification children with typed simulated replies, not clients."""
import json
import os
from pathlib import Path
import select
import shutil
import subprocess
import tempfile
import unittest
from types import SimpleNamespace
from unittest.mock import Mock, patch
import external_platform_clients as clients
import external_platform_checks as checks
from external_platform_support import Private, until

HERE = Path(__file__).resolve().parent
PACKAGE = HERE.parents[3] / "examples/plugins/agent-sidecar"
PANES = {"kind": "panes", "panes": [
    {"pane": "@1", "target": {}, "title": "PROOF-SEED", "cwd": "/original", "agent": None, "state": None},
    {"pane": "@2", "target": {}, "title": "PROOF-PEER", "cwd": "/other", "agent": None, "state": None}]}
PANES["captured"] = PANES["panes"][0]


class FixtureTest(unittest.TestCase):
    def test_headless_cli_refuses_an_adapter_instead_of_claiming_runtime_execution(self):
        result = SimpleNamespace(stdout="", stderr=json.dumps({"error": {"code": "format_unsupported"}}))
        private = SimpleNamespace(run=Mock(return_value=result))
        clients.headless_refusals(private)
        self.assertEqual(private.run.call_count, 5)
        self.assertTrue(all(call.kwargs["success"] is False for call in private.run.call_args_list))
        result.stderr = json.dumps({"outcome": "protocol_failure"})
        with self.assertRaises((AssertionError, KeyError)):
            clients.headless_refusals(private)

    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.package = self.root / "package"
        shutil.copytree(PACKAGE, self.package, ignore=shutil.ignore_patterns("__pycache__"))
        self.state = self.root / "state"
        self.invocation = self.root / "invocation"
        self.invocation.mkdir(mode=0o700)
        self.next_id = 1

    def start(self, name):
        shutil.copyfile(HERE / ("external_platform_" + name + ".py"), self.package / (name + ".py"))
        env = {"PATH": os.environ["PATH"], "PYTHONDONTWRITEBYTECODE": "1",
               "PHUX_PLUGIN_STATE": str(self.state), "PHUX_PLUGIN_INVOCATION": str(self.invocation)}
        child = subprocess.Popen(["python3", "-u", name + ".py"], cwd=self.package, env=env,
                                 stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        self.addCleanup(self.cleanup, child)
        self.send(child, {"type": "hello", "protocol": "stdio-v1", "state_path": str(self.state),
                          "invocation_path": str(self.invocation), "context": {"target": {"session_name": "work"}},
                          "capabilities": ["panes.read", "paths.read", "client.pick", "client.input", "panes.focus",
                                           "panes.resize", "panes.open", "panes.close", "panes.paste", "client.notify"]})
        return child

    @staticmethod
    def cleanup(child):
        if child.poll() is None:
            child.kill()
        child.communicate(timeout=5)
        for stream in (child.stdin, child.stdout, child.stderr):
            stream.close()

    @staticmethod
    def send(child, frame):
        child.stdin.write(json.dumps(frame).encode() + b"\n")
        child.stdin.flush()

    def request(self, child, name):
        self.assertTrue(select.select([child.stdout], [], [], 5)[0], name)
        frame = json.loads(child.stdout.readline())
        self.assertEqual((frame["type"], frame["id"], frame["effect"]["effect"]),
                         ("request", self.next_id, name))
        return frame["effect"]

    def reply(self, child, result):
        self.send(child, {"type": "reply", "id": self.next_id, "result": result})
        self.next_id += 1

    def effect(self, child, name, value):
        effect = self.request(child, name)
        self.reply(child, {"status": "success", "value": value})
        return effect

    def initial_probe(self):
        child = self.start("probe")
        self.effect(child, "read_panes", PANES)
        self.effect(child, "input", {"kind": "input", "text": "PORTABLE_PASTE"})
        self.effect(child, "pick", {"kind": "pick", "id": "other"})
        return child

    def opened_probe(self):
        child = self.initial_probe()
        self.effect(child, "focus_pane", {"kind": "focused"})
        self.effect(child, "read_screen", {"kind": "screen", "text": "CAPTURED-SCREEN-SEED", "truncated": False})
        self.effect(child, "list_paths", {"kind": "paths", "paths": ["/original/picked 'file.txt"], "truncated": False})
        self.effect(child, "resize_pane", {"kind": "resized"})
        self.effect(child, "open_pane", {"kind": "opened", "handle": "only-owned"})
        return child

    def finish_probe(self, child):
        notice = self.effect(child, "notify", {"kind": "notified"})
        self.effect(child, "pick", {"kind": "pick", "id": "close"})
        close = self.effect(child, "close_pane", {"kind": "closed"})
        self.assertEqual(close["handle"], "only-owned")
        self.assertEqual(child.wait(timeout=5), 0, child.stderr.read())
        completion = json.loads(child.stdout.readline())
        self.assertEqual(completion["type"], "complete")
        self.assertEqual(child.stdout.read(), b"")
        return notice, completion

    def test_probe_raw_unknown_is_recorded_once_and_only_owned_ui_continues(self):
        child = self.opened_probe()
        paste = self.request(child, "paste")
        self.assertEqual(paste["text"], "PORTABLE_PASTE")
        result = {"status": "unknown_delivery", "reason": "opaque reason without ACK wording\nsecond line"}
        self.reply(child, result)
        notice, completion = self.finish_probe(child)
        self.assertIn("unknown", notice["message"])
        self.assertNotIn("acknowledged", notice["message"])
        self.assertIn("unknown_delivery", completion["message"])
        receipt = json.loads((self.state / "qualification.json").read_text())
        self.assertTrue(receipt["completed"])
        self.assertEqual(receipt["paste_result"], result)
        pastes = [item for item in receipt["effects"] if item["effect"]["effect"] == "paste"]
        self.assertEqual(len(pastes), 1)
        self.assertEqual(pastes[0]["result"], result)
        self.assertIsNone(pastes[0]["value"])

    def test_probe_other_paste_failures_abort_without_retry_notify_or_close(self):
        for status in ("refused", "cancelled", "unsupported", "stale", "protocol_failure"):
            self.next_id = 1
            child = self.opened_probe()
            self.request(child, "paste")
            result = {"status": status, "reason": "typed input rejection"}
            self.reply(child, result)
            self.assertEqual(child.wait(timeout=5), 1)
            self.assertEqual(child.stdout.read(), b"")
            receipt = json.loads((self.state / "qualification.json").read_text())
            self.assertFalse(receipt["completed"])
            self.assertEqual(receipt["paste_result"], result)

    def test_probe_new_reads_and_courier_are_in_the_actual_child_path(self):
        child = self.initial_probe()
        self.effect(child, "focus_pane", {"kind": "focused"})
        self.effect(child, "read_screen", {"kind": "screen", "text": "CAPTURED-SCREEN-SEED", "truncated": False})
        search = self.effect(child, "list_paths", {"kind": "paths", "paths": ["/original/picked 'file.txt"], "truncated": False})
        self.assertEqual(search, {"effect": "list_paths", "query": "picked"})
        self.effect(child, "resize_pane", {"kind": "resized"})
        self.effect(child, "open_pane", {"kind": "opened", "handle": "only-owned"})
        data = json.loads((self.invocation / "context.json").read_text())
        self.assertEqual((data["session"], data["captured"]), ("work", "@1"))
        paste = self.effect(child, "paste", {"kind": "pasted"})
        self.assertEqual(paste["text"], "PORTABLE_PASTE")
        notice, completion = self.finish_probe(child)
        self.assertIn("acknowledged", notice["message"])
        self.assertIn("success", completion["message"])
        receipt = json.loads((self.state / "qualification.json").read_text())
        self.assertTrue(receipt["completed"])
        self.assertEqual(receipt["paste_result"], {"status": "success", "value": {"kind": "pasted"}})
        self.assertEqual(receipt["invocation_path"], str(self.invocation))
        self.assertFalse((self.state / "context.json").exists())

    def test_unknown_notify_still_aborts_after_raw_unknown_paste(self):
        child = self.opened_probe()
        self.request(child, "paste")
        self.reply(child, {"status": "unknown_delivery", "reason": "raw input has no receipt"})
        self.request(child, "notify")
        self.reply(child, {"status": "unknown_delivery", "reason": "not admitted for non-paste effects"})
        self.assertEqual(child.wait(timeout=5), 1)
        self.assertEqual(child.stdout.read(), b"")
        receipt = json.loads((self.state / "qualification.json").read_text())
        self.assertFalse(receipt["completed"])

    def test_exact_sink_witness_never_promotes_unknown_host_result(self):
        for copies in (1, 2):
            logs = {"@1": self.root / "seed.input", "@2": self.root / "peer.input"}
            logs["@1"].write_bytes(clients.WATCH_BEFORE + clients.PASTE.encode() * copies)
            logs["@2"].write_bytes(clients.FOCUS)
            output = self.root / ("observation-" + str(copies))
            output.mkdir()
            private = SimpleNamespace(root=self.root, output=output)
            result = {"status": "unknown_delivery", "reason": "still unknown"}
            receipt = {"captured": "@1", "selected": "@2", "paste_result": result,
                       "tui_sink_before": {"seed.input": clients.WATCH_BEFORE.hex(), "peer.input": ""},
                       "effects": [{"effect": {"effect": "read_screen"}, "value": {"kind": "screen",
                                    "text": "CAPTURED-SCREEN-SEED", "truncated": False}},
                                   {"effect": {"effect": "list_paths"}, "value": {"kind": "paths",
                                    "paths": [str(self.root / "seed-cwd" / "picked 'file.txt")], "truncated": False}}]}
            def append_watcher(data):
                with logs["@1"].open("ab") as stream:
                    stream.write(data)
            watcher = SimpleNamespace(send=append_watcher)
            def bounded(read, predicate, description):
                return until(read, predicate, description, seconds=0.02)
            with patch.object(checks, "until", bounded):
                if copies == 2:
                    with self.assertRaises(AssertionError):
                        clients.verify_input(private, logs, watcher, ["@1"], receipt)
                else:
                    clients.verify_input(private, logs, watcher, ["@1"], receipt)
                    observed = json.loads((output / "sink-observation.json").read_text())
                    self.assertEqual(observed["host_paste_result"], result)
            self.assertEqual(receipt["paste_result"], result)

    def picker_evidence(self, statuses):
        self.state.mkdir(exist_ok=True)
        output = self.root / "picker-output"
        output.mkdir(exist_ok=True)
        private = SimpleNamespace(root=self.root, output=output, plugin_state=lambda _: self.state)
        payloads = checks.picker_payloads(private)
        logs = {"@1": self.root / "seed.input", "@2": self.root / "peer.input"}
        logs["@1"].write_bytes(b"".join(payloads.values()))
        logs["@2"].write_bytes(b"")
        entries = []
        for index, (mode, status) in enumerate(zip(payloads, statuses)):
            result = {"status": "success", "value": {"kind": "pasted"}}
            if status != "success":
                result = {"status": status, "reason": "typed host outcome"}
            entries.append({"mode": mode, "invocation": "invocation-" + str(index),
                            "text": payloads[mode].decode(), "target": {"resource_handle": "@1"}, "result": result})
        state = {"deliveries": entries, "counts": {"invoked": 3, "attempted": 3,
                 "pasted": statuses.count("success"), "unknown": statuses.count("unknown_delivery")}}
        (self.state / "preferences.json").write_text(json.dumps(state))
        return private, logs, state

    def test_picker_checker_accepts_only_exact_typed_ack_or_unknown_counts(self):
        self.assertIs(clients.verify_picker_results, checks.verify_picker_results)
        for statuses in (["success"] * 3, ["unknown_delivery"] * 3,
                         ["success", "unknown_delivery", "success"]):
            private, logs, state = self.picker_evidence(statuses)
            clients.verify_picker_results(private, logs)
            observed = json.loads((private.output / "picker-delivery.json").read_text())
            self.assertEqual(observed["deliveries"], state["deliveries"])
            self.assertEqual(observed["counts"], state["counts"])

    def test_picker_checker_rejects_false_ack_counts_retries_and_wrong_sink(self):
        private, logs, state = self.picker_evidence(["unknown_delivery"] * 3)
        state["counts"]["pasted"] = 3
        (self.state / "preferences.json").write_text(json.dumps(state))
        with self.assertRaises(AssertionError):
            clients.verify_picker_results(private, logs)
        state["counts"]["pasted"] = 0
        state["deliveries"][1]["invocation"] = state["deliveries"][0]["invocation"]
        (self.state / "preferences.json").write_text(json.dumps(state))
        with self.assertRaises(AssertionError):
            clients.verify_picker_results(private, logs)
        private, logs, state = self.picker_evidence(["success"] * 3)
        logs["@2"].write_bytes(checks.picker_payloads(private)["link"])
        with self.assertRaises(AssertionError):
            clients.verify_picker_results(private, logs)
        logs["@2"].write_bytes(b"")
        with logs["@1"].open("ab") as sink:
            sink.write(checks.picker_payloads(private)["file"])
        with self.assertRaises(AssertionError):
            clients.verify_picker_results(private, logs)

    def test_failure_evidence_is_bounded_and_does_not_follow_symlinks(self):
        source = self.root / "known-fixture.json"
        destination = self.root / "evidence.json"
        source.write_bytes(b"{}")
        Private.save_evidence(source, destination, 4)
        self.assertEqual(destination.read_bytes(), b"{}")
        destination.unlink()
        source.write_bytes(b"oversize")
        Private.save_evidence(source, destination, 4)
        self.assertFalse(destination.exists())
        link = self.root / "untrusted-link.json"
        link.symlink_to(source)
        Private.save_evidence(link, destination, 32)
        self.assertFalse(destination.exists())

    def test_stale_focus_cannot_continue_to_reads_or_paste(self):
        child = self.initial_probe()
        self.request(child, "focus_pane")
        self.reply(child, {"status": "stale", "reason": "catalog generation retired"})
        self.assertEqual(child.wait(timeout=5), 1)
        self.assertEqual(child.stdout.read(), b"")
        receipt = json.loads((self.state / "qualification.json").read_text())
        self.assertFalse(receipt["completed"])
        self.assertIn("catalog generation retired", receipt["error"])

    def test_multiline_negative_preserves_cancel_refusal_and_unknown_delivery(self):
        for status in ("refused", "cancelled", "unknown_delivery"):
            self.next_id = 1
            child = self.start("negative")
            self.effect(child, "read_panes", PANES)
            effect = self.request(child, "paste")
            self.assertIn("\n", effect["text"])
            self.reply(child, {"status": status, "reason": "input receipt test"})
            expected_code = 1 if status == "unknown_delivery" else 0
            self.assertEqual(child.wait(timeout=5), expected_code)
            frames = child.stdout.read()
            self.assertNotIn(b'"type":"request"', frames)
            receipt = json.loads((self.state / "negative.json").read_text())
            self.assertEqual(receipt["status"], status)


if __name__ == "__main__":
    unittest.main()
