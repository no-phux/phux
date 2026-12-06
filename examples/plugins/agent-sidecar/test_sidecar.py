"""Protocol tests use copied packages, not real frontend admission."""
import json
import os
from pathlib import Path
import select
import shutil
import subprocess
import tempfile
import time
import unittest

SOURCE = Path(__file__).resolve().parent
CAPABILITIES = ["panes.read", "client.pick", "client.input", "panes.focus", "panes.open", "panes.close"]
FACTS = {"kind": "panes", "panes": [{"pane": "@7", "target": {}, "title": "Agent seven",
          "cwd": "/work", "agent": "example", "state": "working"}], "captured": None}


class PackageTest(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.package = self.root / "copied-package"
        shutil.copytree(SOURCE, self.package, ignore=shutil.ignore_patterns("__pycache__"))
        self.state = self.root / "state"
        self.couriers = {}
        self.env = {"PATH": os.environ["PATH"], "PHUX_PLUGIN_STATE": str(self.state),
                    "PYTHONDONTWRITEBYTECODE": "1"}

    def start(self, script="sidecar.py", capabilities=CAPABILITIES, invocation=None, context=None,
              courier_field=True, courier_path=None):
        invocation = invocation or Path(tempfile.mkdtemp(dir=self.root, prefix="invocation-"))
        env = {**self.env, "PHUX_PLUGIN_INVOCATION": str(invocation)}
        child = subprocess.Popen(["python3", "-u", script], cwd=self.package, env=env,
                                 stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        self.addCleanup(self.cleanup, child)
        self.couriers[child.pid] = invocation
        if script == "sidecar.py":
            hello = {"type": "hello", "protocol": "stdio-v1", "context": context or {},
                     "capabilities": capabilities, "state_path": str(self.state)}
            if courier_field:
                hello["invocation_path"] = str(courier_path or invocation)
            self.send(child, hello)
        return child

    @staticmethod
    def cleanup(child):
        if child.poll() is None:
            child.kill()
        child.communicate(timeout=5)
        for stream in (child.stdin, child.stdout, child.stderr):
            if stream is not None:
                stream.close()

    @staticmethod
    def send(child, frame):
        child.stdin.write(json.dumps(frame).encode() + b"\n")
        child.stdin.flush()

    def receive(self, child):
        self.assertTrue(select.select([child.stdout], [], [], 5)[0], "child did not respond")
        return json.loads(child.stdout.readline())

    def effect(self, child, name, value):
        frame = self.receive(child)
        self.assertEqual(frame["effect"]["effect"], name)
        self.send(child, {"type": "reply", "id": frame["id"],
                          "result": {"status": "success", "value": value}})
        return frame["effect"]

    def opened(self, child, facts=FACTS):
        self.effect(child, "read_panes", facts)
        self.effect(child, "open_pane", {"kind": "opened", "handle": "owned-1"})

    def closed(self, child):
        effect = self.effect(child, "close_pane", {"kind": "closed"})
        self.assertEqual(effect["handle"], "owned-1")
        self.assertEqual(self.receive(child)["type"], "complete")
        self.assertEqual(child.wait(timeout=5), 0)

    def test_focus_and_persistent_preferences_survive_package_replacement(self):
        child = self.start()
        self.opened(child)
        self.effect(child, "pick", {"kind": "pick", "id": "filter"})
        self.effect(child, "input", {"kind": "input", "text": "Agent"})
        self.effect(child, "pick", {"kind": "pick", "id": "refresh"})
        self.effect(child, "read_panes", FACTS)
        self.effect(child, "pick", {"kind": "pick", "id": "pane-0"})
        closed = self.effect(child, "close_pane", {"kind": "closed"})
        self.assertEqual(closed["handle"], "owned-1")
        focus = self.effect(child, "focus_pane", {"kind": "focused"})
        self.assertEqual(focus["pane"], "@7")
        self.assertEqual(self.receive(child)["type"], "complete")
        self.assertEqual(child.wait(timeout=5), 0)
        saved = json.loads((self.state / "preferences.json").read_text())
        self.assertEqual(saved["filter"], "Agent")
        self.assertEqual(saved["counts"], {"opened": 1, "refreshed": 1, "focused": 1, "closed": 1})
        shutil.rmtree(self.package)
        shutil.copytree(SOURCE, self.package, ignore=shutil.ignore_patterns("__pycache__"))
        child = self.start()
        self.opened(child)
        self.effect(child, "pick", {"kind": "pick", "id": "done"})
        self.closed(child)
        saved = json.loads((self.state / "preferences.json").read_text())
        self.assertEqual(saved["counts"]["opened"], 2)
        self.assertEqual(saved["filter"], "Agent")
        self.assertFalse((self.package / "preferences.json").exists())

    def test_cancellation_closes_only_owned_handle(self):
        child = self.start()
        self.opened(child)
        frame = self.receive(child)
        self.send(child, {"type": "reply", "id": frame["id"],
                          "result": {"status": "cancelled", "reason": "escape"}})
        self.closed(child)

    def test_negative_results_do_not_continue_or_retry(self):
        for status in ("refused", "unsupported", "stale", "unknown_delivery", "protocol_failure"):
            with self.subTest(status=status):
                child = self.start()
                self.opened(child)
                frame = self.receive(child)
                self.send(child, {"type": "reply", "id": frame["id"],
                                  "result": {"status": status, "reason": "test fence"}})
                self.assertEqual(child.stdout.read(), b"")
                self.assertNotEqual(child.wait(timeout=5), 0)

    def test_malformed_oversized_eof_and_wrong_correlation(self):
        frames = [b"{\n", b"x" * 65538 + b"\n", b"[]\n",
                  b'{"type":"reply","type":"reply"}\n',
                  b'{"type":"reply","id":99,"result":{}}\n']
        for data in frames:
            with self.subTest(data=data[:40]):
                child = self.start()
                self.receive(child)
                child.stdin.write(data)
                child.stdin.flush()
                self.assertEqual(child.stdout.read(), b"")
                self.assertNotEqual(child.wait(timeout=5), 0)
        child = self.start()
        self.receive(child)
        child.stdin.close()
        self.assertEqual(child.stdout.read(), b"")
        self.assertNotEqual(child.wait(timeout=5), 0)
        # communicate must not attempt to flush an already closed stdin.
        child.stdin = None

    def test_unsupported_hello_emits_no_effect(self):
        child = self.start(capabilities=[])
        self.assertEqual(child.stdout.read(), b"")
        self.assertNotEqual(child.wait(timeout=5), 0)

    def test_future_preferences_are_not_rewritten(self):
        self.state.mkdir()
        original = '{"version":99,"filter":"future","counts":{}}'
        path = self.state / "preferences.json"
        path.write_text(original)
        child = self.start()
        self.opened(child)
        self.assertEqual(child.stdout.read(), b"")
        self.assertNotEqual(child.wait(timeout=5), 0)
        self.assertEqual(path.read_text(), original)

    def test_concurrent_counter_updates_are_not_lost(self):
        code = ("from pathlib import Path; import os; from state import preferences; "
                "root=Path(os.environ['PHUX_PLUGIN_STATE']); "
                "[preferences(root,counter='concurrent') for _ in range(20)]")
        children = []
        for _ in range(4):
            child = subprocess.Popen(["python3", "-c", code], cwd=self.package, env=self.env,
                                     stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
            self.addCleanup(self.cleanup, child)
            children.append(child)
        for child in children:
            self.assertEqual(child.wait(timeout=10), 0)
        saved = json.loads((self.state / "preferences.json").read_text())
        self.assertEqual(saved["counts"]["concurrent"], 80)

    def render(self, child):
        result = subprocess.run(["python3", "-c", "import sys; from pathlib import Path; import display; "
                                 "print(display.render(Path(sys.argv[1]),Path(sys.argv[2])))",
                                 str(self.couriers[child.pid]), str(self.state)],
                                cwd=self.package, env=self.env, capture_output=True, text=True, timeout=5)
        self.assertEqual(result.returncode, 0, result.stderr)
        return result.stdout

    def panel_text(self, panel, expected):
        deadline = time.monotonic() + 5
        data = b""
        while time.monotonic() < deadline:
            if select.select([panel.stdout], [], [], 0.1)[0]:
                data += os.read(panel.stdout.fileno(), 65536)
                if expected.encode() in data:
                    return data.decode()
        self.fail("panel did not render " + expected)

    def test_panel_uses_bounded_sanitized_invocation_context_not_shared_state(self):
        context = {"target": {"session_name": "Captured session", "host": "host-A"}}
        facts = json.loads(json.dumps(FACTS))
        facts["panes"][0]["title"] = "Agent" + chr(27) + "[31m\nseven"
        child = self.start(context=context)
        self.opened(child, facts)
        self.state.mkdir(exist_ok=True)
        (self.state / "context.json").write_text('{"panes":[{"title":"WRONG_SHARED_SESSION"}]}')
        output = self.render(child)
        self.assertIn("Session: Captured session", output)
        self.assertIn("Host: host-A", output)
        self.assertIn("Agent[31mseven", output)
        self.assertNotIn("WRONG_SHARED_SESSION", output)
        self.assertNotIn(chr(27), output)
        path = self.couriers[child.pid] / "context.json"
        self.assertLess(path.stat().st_size, 32768)
        self.assertFalse((self.package / "context.json").exists())

    def test_simultaneous_same_plugin_couriers_refresh_and_retire_independently(self):
        first = self.start(context={"target": {"session_name": "ONLY-SESSION-A"}})
        second = self.start(context={"target": {"session_name": "ONLY-SESSION-B"}})
        self.opened(first)
        self.opened(second)
        panel_a = self.start("display.py", invocation=self.couriers[first.pid])
        panel_b = self.start("display.py", invocation=self.couriers[second.pid])
        self.assertNotIn("ONLY-SESSION-B", self.panel_text(panel_a, "ONLY-SESSION-A"))
        self.assertNotIn("ONLY-SESSION-A", self.panel_text(panel_b, "ONLY-SESSION-B"))
        self.effect(first, "pick", {"kind": "pick", "id": "refresh"})
        changed = json.loads(json.dumps(FACTS))
        changed["panes"][0]["title"] = "REFRESHED-ONLY-A"
        self.effect(first, "read_panes", changed)
        self.assertIn("REFRESHED-ONLY-A", self.panel_text(panel_a, "REFRESHED-ONLY-A"))
        self.assertNotIn("REFRESHED-ONLY-A", self.render(second))
        shutil.rmtree(self.couriers[first.pid])
        self.assertEqual(panel_a.wait(timeout=3), 0)
        self.assertIsNone(panel_b.poll())
        self.assertFalse(self.couriers[first.pid].exists(), "viewer must not recreate retired courier")
        self.assertTrue((self.couriers[second.pid] / "context.json").exists())

    def test_required_courier_and_wrong_result_kind_fail_closed(self):
        child = self.start(courier_field=False)
        self.assertEqual(child.wait(timeout=5), 1)
        self.assertEqual(child.stdout.read(), b"")
        child = self.start(courier_path=self.state)
        self.assertEqual(child.wait(timeout=5), 1)
        self.assertEqual(child.stdout.read(), b"")
        child = self.start()
        self.effect(child, "read_panes", {"kind": "screen", "text": "not pane facts", "truncated": False})
        self.assertEqual(child.stdout.read(), b"")
        self.assertNotEqual(child.wait(timeout=5), 0)

    def test_standalone_template_refuses_without_an_action_courier(self):
        result = subprocess.run(["python3", "display.py"], cwd=self.package, env=self.env,
                                capture_output=True, text=True, timeout=5)
        self.assertEqual(result.returncode, 2)
        self.assertEqual(result.stdout, "")
        self.assertIn("Session agent context action", result.stderr)

    def test_remote_primary_pane_refusal_has_no_socket_or_shared_path_fallback(self):
        child = self.start()
        self.effect(child, "read_panes", FACTS)
        frame = self.receive(child)
        self.assertEqual(frame["effect"]["effect"], "open_pane")
        self.send(child, {"type": "reply", "id": frame["id"], "result": {"status": "refused",
                          "reason": "remote primary cannot execute installed local package"}})
        self.assertEqual(child.wait(timeout=5), 1)
        self.assertEqual(child.stdout.read(), b"")
        self.assertIn(b"remote primary", child.stderr.read())
        self.assertFalse((self.state / "preferences.json").exists())

    def test_presentation_bounds_report_omitted_rows(self):
        facts = {"kind": "panes", "captured": None, "panes": [
            {"pane": "@" + str(i), "target": {}, "title": "λ" * 128, "cwd": "界" * 64,
             "agent": "λ" * 64, "state": "working"} for i in range(32)]}
        child = self.start()
        self.opened(child, facts)
        path = self.couriers[child.pid] / "context.json"
        self.assertLess(path.stat().st_size, 32768)
        self.assertTrue(json.loads(path.read_text())["truncated"])
        self.assertIn("Panel rows truncated", self.render(child))

    def test_supervised_worker_state_survives_restart(self):
        for expected in (1, 2):
            child = self.start("worker.py")
            deadline = time.monotonic() + 5
            path = self.state / "worker.json"
            while time.monotonic() < deadline:
                if path.exists() and json.loads(path.read_text())["pid"] == child.pid:
                    break
                time.sleep(0.02)
            self.assertEqual(json.loads(path.read_text())["pid"], child.pid)
            child.terminate()
            self.assertEqual(child.wait(timeout=5), 0)
            self.assertEqual(json.loads(path.read_text())["status"], "stopped")
            settings = json.loads((self.state / "preferences.json").read_text())
            self.assertEqual(settings["counts"]["worker_starts"], expected)


if __name__ == "__main__":
    unittest.main()
