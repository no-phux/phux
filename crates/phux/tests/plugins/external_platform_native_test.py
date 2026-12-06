"""Unit contracts only; these tests do not claim native qualification."""
import json
from pathlib import Path
import struct
import tempfile
import types
import tomllib
import unittest
from unittest.mock import Mock, patch
import zlib

import external_platform_native as driver
from external_platform_native_support import Native, decode_row, png_pixels, predictor
from external_platform_support import clean_environment, stop

HERE = Path(__file__).resolve().parent


def chunk(kind, data):
    body = kind + data
    return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))


class NativeContracts(unittest.TestCase):
    def test_rgba_evidence_checks_actual_decoded_pixels(self):
        with tempfile.TemporaryDirectory() as root:
            path = Path(root) / "sample.png"
            header = chunk(b"IHDR", struct.pack(">IIBBBBB", 256, 2, 8, 6, 0, 0, 0))
            row = b"".join(bytes((i, 255 - i, i // 2, 255)) for i in range(256))
            raw = b"\0" + row + b"\0" + row
            png = b"\x89PNG\r\n\x1a\n" + header + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")
            path.write_bytes(png)
            self.assertEqual(png_pixels(path), (256, 2))
            constant = b"\x89PNG\r\n\x1a\n" + header + chunk(b"IDAT", zlib.compress(b"\0" * len(raw)))
            path.write_bytes(constant + chunk(b"IEND", b""))
            with self.assertRaisesRegex(AssertionError, "variation"):
                png_pixels(path)
            # Native titlebar padding can be flat; real content starts below it.
            header = chunk(b"IHDR", struct.pack(">IIBBBBB", 256, 130, 8, 6, 0, 0, 0))
            raw = b"\0" * (128 * (1 + len(row))) + b"\0" + row + b"\0" + row
            path.write_bytes(b"\x89PNG\r\n\x1a\n" + header
                             + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))
            self.assertEqual(png_pixels(path), (256, 130))

    def test_png_filter_predictors(self):
        self.assertEqual([predictor(f, 10, 20, 5) for f in range(5)], [0, 10, 20, 15, 20])
        self.assertEqual(decode_row(1, b"abcd\0\0\0\0", b"\0" * 8), bytearray(b"abcdabcd"))
        with self.assertRaises(AssertionError):
            predictor(9, 1, 2, 3)

    def test_driver_launch_is_native_inactive_explicit_and_owned(self):
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            output = root / "evidence"
            output.mkdir()
            private = types.SimpleNamespace(root=root, output=output, env=clean_environment(root), route=root / "s", phux=root / "dev-phux")
            executable = root / "dev-rune"
            executable.write_bytes(b"unit fixture; not executed")
            child = types.SimpleNamespace(pid=1234, poll=lambda: 0)
            with patch("external_platform_native_support.subprocess.Popen", return_value=child) as popen:
                native = Native(private, executable, "owned", [{"t": 1, "type": "mark", "name": "end"}],
                                [("drawn", 1)], 2)
                native.close()
            argv = popen.call_args.args[0]
            self.assertIn("--window-script", argv)
            self.assertNotIn("--script", argv)
            self.assertNotIn("--snap", argv)
            self.assertNotIn("--tree", argv)
            env = popen.call_args.kwargs["env"]
            self.assertEqual(env["RUNE_OPEN_INACTIVE"], "1")
            self.assertEqual(env["PHUX_RUNE_QUALIFICATION"], str(output / "owned-plan.json"))
            self.assertEqual(json.loads((output / "owned-process.json").read_text())["pid"], 1234)

    def test_post_spawn_digest_failure_reaps_exact_child_and_closes_log(self):
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            output = root / "evidence"
            output.mkdir()
            private = types.SimpleNamespace(root=root, output=output, env=clean_environment(root),
                                            route=root / "s", phux=root / "dev-phux")
            child = Mock(pid=1234)
            child.poll.return_value = None
            child.wait.return_value = 0
            with patch("external_platform_native_support.subprocess.Popen", return_value=child) as popen, \
                 patch("external_platform_native_support.digest", side_effect=PermissionError("unreadable binary")), \
                 patch("external_platform_native_support.stop", wraps=stop) as stopped:
                with self.assertRaisesRegex(PermissionError, "unreadable binary"):
                    Native(private, root / "dev-rune", "unreadable", [], [("drawn", 1)], 2)
            popen.assert_called_once()
            stopped.assert_called_once_with(child)
            child.terminate.assert_called_once_with()
            child.wait.assert_called_once_with(timeout=5)
            child.kill.assert_not_called()
            self.assertTrue(popen.call_args.kwargs["stdout"].closed)
            self.assertIs(popen.call_args.kwargs["stdout"], popen.call_args.kwargs["stderr"])

    def test_native_script_uses_user_keys_clicks_and_not_unsupported_orchestration(self):
        events = json.loads((HERE / "external_platform_native.json").read_text())
        forbidden = {"resize", "window", "shortcut", "menu", "close_request", "quit_request"}
        self.assertFalse(any(e.get("type") in forbidden for e in events))
        self.assertEqual(events[0], {"t": 1.0, "focus": True})
        self.assertTrue(any(e.get("name") == "6" and e.get("cmd") and e.get("alt") for e in events))
        self.assertTrue(any(e.get("key") == "extension-health-plugin-0" for e in events))
        self.assertTrue(any(e.get("paste") == "NATIVE_INTERNAL_PASTE" for e in events))

    def test_native_user_bindings_use_the_declared_rune_table(self):
        rune = tomllib.loads(driver.native_bindings())["rune"]
        self.assertFalse(rune["copy-on-select"])
        self.assertEqual(json.loads(rune["keys"]["cmd+alt+6"].removeprefix("plugin:")),
                         ["com.phux.example.agent-sidecar", "probe"])
        self.assertEqual(len(rune["keys"]), 6)

    def test_independent_sink_evidence_requires_exactly_once_on_only_captured_target(self):
        with tempfile.TemporaryDirectory() as root:
            first, second = Path(root) / "first", Path(root) / "second"
            first.write_bytes(b"MARK")
            second.write_bytes(b"")
            logs = {"@1": first, "@2": second}
            driver.assert_once(logs, b"MARK", "@1")
            first.write_bytes(b"MARKMARK")
            with self.assertRaises(AssertionError):
                driver.assert_once(logs, b"MARK", "@1")
            first.write_bytes(b"MARK")
            second.write_bytes(b"MARK")
            with self.assertRaises(AssertionError):
                driver.assert_once(logs, b"MARK", "@1")

    def test_unknown_paste_result_stays_unknown_without_fabricated_success(self):
        result = {"status": "unknown_delivery", "message": "sent once without receipt"}
        paste = {"effect": {"effect": "paste"}, "value": None, "result": result}
        receipt = {"paste_result": result, "effects": [paste]}
        self.assertEqual(driver.check_paste_result(receipt), result)
        paste["value"] = {"kind": "pasted"}
        with self.assertRaisesRegex(AssertionError, "invented"):
            driver.check_paste_result(receipt)

    def test_topology_fold_retires_old_private_geometry_without_serializing_it(self):
        def split(left, right, ratio=0.5):
            return {"split": {"dir": "horizontal", "left": left, "right": right, "ratio": ratio}}
        def document(local, shared):
            return {"client": {"layout": local, "replica": {"groups": [{"tree": shared}]}}}
        first, second, third = ({"leaf": value} for value in (1, 2, 3))
        shared = split(first, second)
        local = split(first, second, 0.62)
        changed = split(split(first, third), second)
        documents = {"baseline": document(shared, shared), "dragged": document(local, shared),
                     "topology": document(changed, changed)}
        driver.check_geometry(documents, document(changed, changed))
        stale = split(split(first, third), second, 0.62)
        documents["topology"] = document(stale, changed)
        with self.assertRaisesRegex(AssertionError, "retired topology"):
            driver.check_geometry(documents, document(changed, changed))

    def test_editor_paste_requires_presented_text_and_never_leaks_to_terminal(self):
        with tempfile.TemporaryDirectory() as root:
            sink = Path(root) / "sink"
            sink.write_bytes(b"")
            documents = {
                "selection": {"client": {"selection": {"state": "text", "text": "CAPTURED-SCREEN-SEED"}}},
                "paste-field": {"focus_key": "palette-query", "elements": [
                    {"key": "palette-query", "text": "NATIVE_INTERNAL_PASTE", "exiting": False}]},
            }
            driver.check_selection({"@1": sink}, documents)
            sink.write_bytes(b"NATIVE_INTERNAL_PASTE")
            with self.assertRaisesRegex(AssertionError, "leaked"):
                driver.check_selection({"@1": sink}, documents)

    def test_failed_assertions_are_recorded_never_accepted(self):
        report = {"passed": [], "failures": []}
        def fail():
            raise AssertionError("private ratio leaked")
        driver.record_check(report, "geometry", fail)
        self.assertEqual(report["passed"], [])
        self.assertEqual(report["failures"], [{"phase": "geometry", "error": "private ratio leaked"}])


if __name__ == "__main__":
    unittest.main()
