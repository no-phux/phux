"""Copied-package protocol tests, not native adapter/host-search acceptance."""
import json
import os
from pathlib import Path
import select
import shlex
import shutil
import subprocess
import tempfile
import unittest

SOURCE = Path(__file__).resolve().parent
CAPABILITIES = ["panes.read", "paths.read", "client.input", "client.pick", "panes.paste"]


class PickerTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.package = self.root / "copied-package"
        shutil.copytree(SOURCE, self.package, ignore=shutil.ignore_patterns("__pycache__"))

    def start(self, mode="file", capabilities=CAPABILITIES, invocation_field=True):
        invocation = tempfile.mkdtemp(dir=self.root, prefix="invocation-")
        env = {"PATH": os.environ["PATH"], "PHUX_PLUGIN_STATE": str(self.root / "state"),
               "PHUX_PLUGIN_INVOCATION": invocation, "PYTHONDONTWRITEBYTECODE": "1"}
        child = subprocess.Popen(["python3", "-u", "picker.py", mode], cwd=self.package, env=env,
                                 stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        self.addCleanup(self.cleanup, child)
        hello = {"type": "hello", "protocol": "stdio-v1", "context": {"observed": True,
                 "target": {"transport": "ssh", "resource_handle": "remote/@7"}},
                 "state_path": str(self.root / "state"), "capabilities": capabilities}
        if invocation_field:
            hello["invocation_path"] = invocation
        self.send(child, hello)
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

    def receive(self, child):
        self.assertTrue(select.select([child.stdout], [], [], 5)[0], "child did not respond")
        return json.loads(child.stdout.readline())

    def request(self, child, effect, request_id):
        frame = self.receive(child)
        self.assertEqual((frame["type"], frame["id"], frame["effect"]["effect"]),
                         ("request", request_id, effect))
        return frame["effect"]

    def reply(self, child, request_id, result):
        self.send(child, {"type": "reply", "id": request_id, "result": result})

    def success(self, child, request_id, value):
        self.reply(child, request_id, {"status": "success", "value": value})

    def query(self, child, text="", request_id=1):
        self.request(child, "input", request_id)
        self.success(child, request_id, {"kind": "input", "text": text})
        effect = self.request(child, "list_paths", request_id + 1)
        self.assertEqual(effect, {"effect": "list_paths", "query": text})

    def paths(self, child, paths=None, truncated=False, request_id=2):
        if paths is None:
            paths = ["/remote/a 'file"]
        self.success(child, request_id, {"kind": "paths", "paths": paths, "truncated": truncated})
        return self.request(child, "pick", request_id + 1)

    def finished(self, child, code=0):
        if code == 0:
            self.assertEqual(self.receive(child)["type"], "complete")
        self.assertEqual(child.wait(timeout=5), code)
        self.assertEqual(child.stdout.read(), b"")

    def test_remote_scope_and_quoted_paste_are_host_delegated(self):
        child = self.start()
        self.query(child, "nested")
        rows = self.paths(child)
        self.assertEqual(rows["items"][0]["label"], "/remote/a 'file")
        self.success(child, 3, {"kind": "pick", "id": "0"})
        paste = self.request(child, "paste", 4)
        self.assertEqual(shlex.split(paste["text"]), ["/remote/a 'file"])
        self.success(child, 4, {"kind": "pasted"})
        self.finished(child)
        saved = json.loads((self.root / "state/preferences.json").read_text())
        self.assertEqual(saved["counts"]["pasted"], 1)

    def test_truncated_and_empty_results_offer_explicit_query_refinement(self):
        child = self.start()
        self.query(child, "broad")
        pick = self.paths(child, [], truncated=True)
        self.assertIn("truncated", pick["title"])
        self.assertEqual(pick["items"][0]["id"], "refine")
        self.success(child, 3, {"kind": "pick", "id": "refine"})
        self.query(child, "narrow", request_id=4)
        self.paths(child, ["/remote/chosen"], request_id=5)
        self.success(child, 6, {"kind": "pick", "id": "0"})
        self.assertEqual(self.request(child, "paste", 7)["text"], "/remote/chosen")
        self.success(child, 7, {"kind": "pasted"})
        self.finished(child)

    def test_project_uses_containing_host_directories_not_local_stat(self):
        child = self.start(mode="project")
        self.query(child)
        pick = self.paths(child, ["/remote/project/src/a.rs", "/remote/project/src/b.rs"])
        self.assertEqual(pick["items"][0]["label"], "/remote/project/src")
        self.assertEqual(len(pick["items"]), 2)  # one unique directory + Refine
        self.reply(child, 3, {"status": "cancelled", "reason": "test"})
        self.finished(child)

    def test_links_read_screen_and_omit_clipped_final_url(self):
        child = self.start(mode="link")
        self.assertEqual(self.request(child, "read_screen", 1), {"effect": "read_screen"})
        self.success(child, 1, {"kind": "screen", "text": "https://example.invalid/good\nhttps://clipped.invalid/part",
                                "truncated": True})
        pick = self.request(child, "pick", 2)
        self.assertEqual([row["id"] for row in pick["items"]], ["0", "refine"])
        self.assertIn("truncated", pick["title"])
        self.success(child, 2, {"kind": "pick", "id": "refine"})
        self.request(child, "read_screen", 3)
        self.success(child, 3, {"kind": "screen", "text": "https://example.invalid/a?x=1&y=2\n", "truncated": False})
        self.request(child, "pick", 4)
        self.success(child, 4, {"kind": "pick", "id": "0"})
        text = self.request(child, "paste", 5)["text"]
        self.assertEqual(shlex.split(text), ["https://example.invalid/a?x=1&y=2"])
        self.success(child, 5, {"kind": "pasted"})
        self.finished(child)

    def test_negative_replies_never_paste_or_retry(self):
        for status in ("cancelled", "refused", "unsupported", "stale", "unknown_delivery", "protocol_failure"):
            with self.subTest(status=status):
                child = self.start()
                self.query(child)
                self.paths(child)
                self.reply(child, 3, {"status": status, "reason": "test"})
                self.finished(child, code=0 if status == "cancelled" else 1)

    def test_warming_refusal_is_not_an_empty_success_or_retry(self):
        child = self.start()
        self.query(child)
        self.reply(child, 2, {"status": "refused", "reason": "path index warming; invoke again later"})
        self.finished(child, code=1)
        self.assertIn(b"warming", child.stderr.read())

    def test_multiline_unknown_paste_is_recorded_but_not_retried_or_acknowledged(self):
        child = self.start()
        self.query(child)
        path = "/remote/multi\nline 'file"
        self.paths(child, [path])
        self.success(child, 3, {"kind": "pick", "id": "0"})
        self.assertEqual(shlex.split(self.request(child, "paste", 4)["text"]), [path])
        self.reply(child, 4, {"status": "unknown_delivery", "reason": "ack lost"})
        self.finished(child, code=1)
        counts = json.loads((self.root / "state/preferences.json").read_text())["counts"]
        self.assertEqual(counts, {"invoked": 1, "attempted": 1, "unknown": 1})
        entry = json.loads((self.root / "state/preferences.json").read_text())["deliveries"][0]
        self.assertEqual(entry["result"], {"status": "unknown_delivery", "reason": "ack lost"})
        self.assertEqual(shlex.split(entry["text"]), [path])
        self.assertEqual(entry["target"]["resource_handle"], "remote/@7")

    def test_paste_negative_results_are_preserved_and_stop_without_success(self):
        for index, status in enumerate(("refused", "stale", "unsupported", "protocol_failure", "cancelled"), 1):
            child = self.start()
            self.query(child)
            self.paths(child)
            self.success(child, 3, {"kind": "pick", "id": "0"})
            self.request(child, "paste", 4)
            result = {"status": status, "reason": "opaque typed refusal"}
            self.reply(child, 4, result)
            self.finished(child, code=0 if status == "cancelled" else 1)
            state = json.loads((self.root / "state/preferences.json").read_text())
            self.assertEqual(state["deliveries"][-1]["result"], result)
            self.assertEqual(state["counts"].get("pasted", 0), 0)
            self.assertEqual(state["counts"]["failed"], index)
            self.assertEqual(state["counts"]["attempted"], index)

    def test_paths_limits_and_wrong_kind_fail_without_fallback(self):
        values = [{"kind": "panes", "panes": []},
                  {"kind": "paths", "paths": ["x"] * 129, "truncated": False},
                  {"kind": "paths", "paths": ["x" * 1025], "truncated": False},
                  {"kind": "paths", "paths": ["a\0b"], "truncated": False},
                  {"kind": "paths", "paths": ["a", "a"], "truncated": False},
                  {"kind": "paths", "paths": [str(i) + "x" * 1023 for i in range(9)], "truncated": False}]
        for value in values:
            child = self.start()
            self.query(child)
            self.success(child, 2, value)
            self.finished(child, code=1)

    def test_query_limit_and_missing_required_courier(self):
        child = self.start()
        self.request(child, "input", 1)
        self.success(child, 1, {"kind": "input", "text": "λ" * 513})
        self.finished(child, code=1)
        child = self.start(invocation_field=False)
        self.finished(child, code=1)

    def test_screen_limits_and_no_title_fallback(self):
        for value in ({"kind": "screen", "text": "x" * 8193, "truncated": True},
                      {"kind": "panes", "panes": [{"title": "https://not-screen.invalid"}]}):
            child = self.start(mode="link")
            self.request(child, "read_screen", 1)
            self.success(child, 1, value)
            self.finished(child, code=1)

    def test_invalid_correlation_boolean_id_and_missing_capability(self):
        for request_id in (2, True):
            child = self.start()
            self.request(child, "input", 1)
            self.success(child, request_id, {"kind": "input", "text": ""})
            self.finished(child, code=1)
        child = self.start(capabilities=[])
        self.finished(child, code=1)


if __name__ == "__main__":
    unittest.main()
