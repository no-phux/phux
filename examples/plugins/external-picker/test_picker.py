import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

SOURCE = Path(__file__).resolve().parent


class PickerTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.package = self.root / "copied-package"
        shutil.copytree(SOURCE, self.package, ignore=shutil.ignore_patterns("__pycache__"))
        self.cwd = self.root / "captured"
        self.cwd.mkdir()
        (self.cwd / "a 'file").write_text("test")

    def start(self, mode="file", capabilities=None, target=None):
        env = {"PATH": os.environ["PATH"], "PHUX_PLUGIN_STATE": str(self.root / "state"),
               "PYTHONDONTWRITEBYTECODE": "1"}
        child = subprocess.Popen(["python3", "picker.py", mode], cwd=self.package, env=env,
                                 stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                 stderr=subprocess.PIPE, text=True)
        self.addCleanup(self.cleanup, child)
        context = {"observed": True, "target": target or {"transport": "uds"}}
        self.send(child, {"type": "hello", "protocol": "stdio-v1", "context": context,
                          "state_path": str(self.root / "state"),
                          "capabilities": capabilities if capabilities is not None else
                          ["panes.read", "client.pick", "panes.paste"]})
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
        child.stdin.write(json.dumps(frame) + "\n")
        child.stdin.flush()

    def request(self, child, effect, request_id):
        frame = json.loads(child.stdout.readline())
        self.assertEqual((frame["type"], frame["id"], frame["effect"]["effect"]),
                         ("request", request_id, effect))
        return frame["effect"]

    def reply(self, child, request_id, result):
        self.send(child, {"type": "reply", "id": request_id, "result": result})

    def facts(self, child):
        self.request(child, "read_panes", 1)
        self.reply(child, 1, {"status": "success", "value": {"kind": "panes", "panes": [],
                   "captured": {"cwd": str(self.cwd)}}})

    def test_quoted_paste_and_ack(self):
        child = self.start()
        self.facts(child)
        pick = self.request(child, "pick", 2)
        self.assertEqual(len(pick["items"]), 1)
        self.reply(child, 2, {"status": "success", "value": {"kind": "pick", "id": "0"}})
        paste = self.request(child, "paste", 3)
        import shlex
        self.assertEqual(shlex.split(paste["text"]), [str(self.cwd / "a 'file")])
        self.reply(child, 3, {"status": "success", "value": {"kind": "pasted"}})
        self.assertEqual(json.loads(child.stdout.readline())["type"], "complete")
        self.assertEqual(child.wait(timeout=5), 0)

    def test_negative_replies_never_paste(self):
        for status in ("cancelled", "refused", "unsupported", "stale", "unknown_delivery", "protocol_failure"):
            with self.subTest(status=status):
                child = self.start()
                self.facts(child)
                self.request(child, "pick", 2)
                self.reply(child, 2, {"status": status, "reason": "test"})
                if status == "cancelled":
                    self.assertEqual(json.loads(child.stdout.readline())["type"], "complete")
                    self.assertEqual(child.wait(timeout=5), 0)
                else:
                    self.assertEqual(child.stdout.read(), "")
                    self.assertNotEqual(child.wait(timeout=5), 0)

    def test_remote_cwd_is_not_a_local_listing(self):
        for target in ({"transport": "ssh"}, {"transport": "uds", "satellite": "remote"},
                       {"transport": "quic"}):
            child = self.start(target=target)
            self.facts(child)
            self.assertEqual(child.stdout.read(), "")
            self.assertNotEqual(child.wait(timeout=5), 0)
            self.assertIn("refused", child.stderr.read())

    def test_unknown_paste_delivery_is_not_retried_or_counted(self):
        child = self.start()
        self.facts(child)
        self.request(child, "pick", 2)
        self.reply(child, 2, {"status": "success", "value": {"kind": "pick", "id": "0"}})
        self.request(child, "paste", 3)
        self.reply(child, 3, {"status": "unknown_delivery", "reason": "ack lost"})
        self.assertEqual(child.stdout.read(), "")
        self.assertNotEqual(child.wait(timeout=5), 0)
        state = json.loads((self.root / "state/preferences.json").read_text())
        self.assertEqual(state["counts"], {"opened": 1})

    def test_project_and_link_variants(self):
        (self.cwd / "project one").mkdir()
        child = self.start(mode="project")
        self.facts(child)
        pick = self.request(child, "pick", 2)
        self.assertEqual(pick["items"][0]["label"], str(self.cwd / "project one"))
        self.reply(child, 2, {"status": "cancelled", "reason": "test"})
        self.assertEqual(json.loads(child.stdout.readline())["type"], "complete")
        self.assertEqual(child.wait(timeout=5), 0)
        child = self.start(mode="link", target={"transport": "ssh"})
        self.request(child, "read_panes", 1)
        self.reply(child, 1, {"status": "success", "value": {"kind": "panes", "captured": None,
                   "panes": [{"title": "Read https://example.invalid/a?x=1&y=2"}]}})
        pick = self.request(child, "pick", 2)
        self.assertEqual(pick["items"][0]["label"], "https://example.invalid/a?x=1&y=2")
        self.reply(child, 2, {"status": "success", "value": {"kind": "pick", "id": "0"}})
        paste = self.request(child, "paste", 3)
        self.assertIn("'", paste["text"])
        self.reply(child, 3, {"status": "success", "value": {"kind": "pasted"}})
        self.assertEqual(json.loads(child.stdout.readline())["type"], "complete")
        self.assertEqual(child.wait(timeout=5), 0)

    def test_invalid_correlation_and_missing_capability(self):
        child = self.start()
        self.request(child, "read_panes", 1)
        self.reply(child, 2, {"status": "success", "value": {"kind": "panes"}})
        self.assertEqual(child.stdout.read(), "")
        self.assertNotEqual(child.wait(timeout=5), 0)
        child = self.start(capabilities=[])
        self.assertEqual(child.stdout.read(), "")
        self.assertNotEqual(child.wait(timeout=5), 0)


if __name__ == "__main__":
    unittest.main()
