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
        self.env = {"PATH": os.environ["PATH"], "PHUX_PLUGIN_STATE": str(self.state),
                    "PYTHONDONTWRITEBYTECODE": "1"}

    def start(self, script="sidecar.py", capabilities=CAPABILITIES):
        child = subprocess.Popen(["python3", "-u", script], cwd=self.package, env=self.env,
                                 stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        self.addCleanup(self.cleanup, child)
        if script == "sidecar.py":
            self.send(child, {"type": "hello", "protocol": "stdio-v1", "context": {},
                              "capabilities": capabilities, "state_path": str(self.state)})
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

    def opened(self, child):
        self.effect(child, "read_panes", FACTS)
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
        focus = self.effect(child, "focus_pane", {"kind": "focused"})
        self.assertEqual(focus["pane"], "@7")
        self.closed(child)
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

    def test_display_does_not_render_another_invocations_session(self):
        self.state.mkdir()
        (self.state / "context.json").write_text('{"panes":[{"title":"DO_NOT_RENDER_OTHER_SESSION"}]}')
        (self.state / "preferences.json").write_text(json.dumps({"filter": chr(27) + "unsafe", "counts": {"focused": 1}}))
        result = subprocess.run(["python3", "-c", "import sys; from pathlib import Path; import display; "
                                 "print(display.render(Path(sys.argv[1])))", str(self.state)],
                                cwd=self.package, env=self.env, capture_output=True, text=True, timeout=5)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertNotIn("DO_NOT_RENDER_OTHER_SESSION", result.stdout)
        self.assertNotIn(chr(27), result.stdout)
        self.assertIn("focused: 1", result.stdout)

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
