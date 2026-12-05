"""Execute copied qualification children with typed simulated replies, not clients."""
import json
import os
from pathlib import Path
import select
import shutil
import subprocess
import tempfile
import unittest

HERE = Path(__file__).resolve().parent
PACKAGE = HERE.parents[3] / "examples/plugins/agent-sidecar"
PANES = {"kind": "panes", "panes": [
    {"pane": "@1", "target": {}, "title": "PROOF-SEED", "cwd": "/original", "agent": None, "state": None},
    {"pane": "@2", "target": {}, "title": "PROOF-PEER", "cwd": "/other", "agent": None, "state": None}]}
PANES["captured"] = PANES["panes"][0]


class FixtureTest(unittest.TestCase):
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
        self.effect(child, "notify", {"kind": "notified"})
        self.effect(child, "pick", {"kind": "pick", "id": "close"})
        close = self.effect(child, "close_pane", {"kind": "closed"})
        self.assertEqual(close["handle"], "only-owned")
        self.assertEqual(child.wait(timeout=5), 0, child.stderr.read())
        self.assertEqual(json.loads(child.stdout.readline())["type"], "complete")
        receipt = json.loads((self.state / "qualification.json").read_text())
        self.assertTrue(receipt["completed"])
        self.assertEqual(receipt["invocation_path"], str(self.invocation))
        self.assertFalse((self.state / "context.json").exists())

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
