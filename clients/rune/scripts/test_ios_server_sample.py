"""Read-only stall sampling owns only its recorder and the fixture server PID."""
import json
import os
from pathlib import Path
import plistlib
import subprocess
import tempfile
import unittest
from unittest.mock import Mock, patch

from test_ios_build import build, qualify


class ServerSampleTests(unittest.TestCase):
    def setUp(self):
        self.module = qualify._sampler
        self.server = Mock(pid=1234)
        self.server.poll.return_value = None
        self.recorder = Mock(pid=5678)
        self.recorder.wait.return_value = 0

    def start(self, root):
        with patch.dict(os.environ, {"RUNE_QUALIFICATION_SAMPLE_SERVER": "1"}), \
                patch.object(self.module.subprocess, "Popen", return_value=self.recorder) as spawn:
            sample = self.module.start(self.server, root)
        return sample, spawn

    def test_disabled_capture_does_not_inspect_or_spawn_any_process(self):
        with patch.dict(os.environ, {}, clear=True), patch.object(self.module.subprocess, "Popen") as spawn:
            self.assertIsNone(self.module.start(None, Path("/unused")))
        spawn.assert_not_called()

    def test_records_only_exact_owned_server_and_recorder_with_fixed_bounds(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            sample, spawn = self.start(root)
            self.assertEqual(spawn.call_args.args[0], [
                "/usr/bin/sample", "1234", "150", "100",
                "-file", str(root / "server.sample.txt")])
            self.assertNotIn("-mayDie", spawn.call_args.args[0])
            self.assertNotIn("shell", spawn.call_args.kwargs)
            (root / "server.sample.txt").write_text("Analysis (pid 1234)\n  5 Thread_1\n")
            sample.finish()
            receipt = json.loads((root / "server-sample.json").read_text())
            self.assertEqual((receipt["target_pid"], receipt["recorder_pid"]), (1234, 5678))
            self.assertEqual(receipt["exit"], 0)
            self.assertTrue(receipt["retained"])
            self.server.terminate.assert_not_called()
            self.server.kill.assert_not_called()
            self.recorder.kill.assert_not_called()

    def test_dead_target_is_never_replaced_by_name_or_port_lookup(self):
        self.server.poll.return_value = 1
        with tempfile.TemporaryDirectory() as temporary, \
                patch.dict(os.environ, {"RUNE_QUALIFICATION_SAMPLE_SERVER": "1"}), \
                patch.object(self.module.subprocess, "Popen") as spawn:
            with self.assertRaisesRegex(ValueError, "owned server"):
                self.module.start(self.server, Path(temporary))
            spawn.assert_not_called()

    def test_existing_report_is_never_overwritten(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            report = root / "server.sample.txt"
            report.write_text("previous evidence")
            with self.assertRaisesRegex(ValueError, "already exists"):
                self.start(root)
            self.assertEqual(report.read_text(), "previous evidence")

    def test_sampling_starts_after_container_setup_immediately_before_actual_launch(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            documents = root / "Documents"
            documents.mkdir()
            lane = qualify.Qualification(root, root, root, root)
            lane.udid = "OWNED"
            lane.server = self.server
            lane.configuration = {"token": "never-in-sample-arguments"}
            sequence = []
            lane.app_documents = Mock(side_effect=lambda: sequence.append("container") or documents)
            lane.simctl = Mock(side_effect=lambda command, *args, **kwargs:
                               sequence.append(command) or f"{qualify.BUNDLE_ID}: 4321\n")
            with patch.object(self.module, "start",
                              side_effect=lambda server, out: sequence.append("sample") or self.recorder):
                self.assertEqual(lane.launch(root / "socket"), 4321)
            self.assertEqual(sequence, ["install", "container", "sample", "launch"])
            self.assertIs(lane.server_sampler, self.recorder)

    def test_spawn_failure_is_retained_and_fails_closed(self):
        with tempfile.TemporaryDirectory() as temporary, \
                patch.dict(os.environ, {"RUNE_QUALIFICATION_SAMPLE_SERVER": "1"}), \
                patch.object(self.module.subprocess, "Popen", side_effect=OSError("unavailable")):
            root = Path(temporary)
            with self.assertRaises(OSError):
                self.module.start(self.server, root)
            receipt = json.loads((root / "server-sample.json").read_text())
            self.assertFalse(receipt["retained"])
            self.assertIsNone(receipt["recorder_pid"])

    def test_receipt_failure_after_spawn_reaps_recorder_before_ownership_handoff(self):
        with tempfile.TemporaryDirectory() as temporary, \
                patch.object(self.module.ServerSample, "write_receipt",
                             side_effect=[None, OSError("receipt unavailable")]):
            with self.assertRaises(OSError):
                self.start(Path(temporary))
            self.recorder.kill.assert_called_once_with()
            self.recorder.wait.assert_called_once_with(timeout=10)
            self.server.kill.assert_not_called()

    def test_nonzero_exit_or_missing_report_never_claims_retained_stacks(self):
        for code, report in ((1, True), (0, False), (0, True)):
            with self.subTest(code=code, report=report), tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary)
                sample, _ = self.start(root)
                self.recorder.wait.return_value = code
                if report:
                    (root / "server.sample.txt").write_bytes(b"")  # An empty report is not evidence.
                with self.assertRaisesRegex(ValueError, "server sample"):
                    sample.finish()
                self.assertFalse(json.loads((root / "server-sample.json").read_text())["retained"])

    def test_symbol_only_report_and_a_foreign_pid_are_not_stack_evidence(self):
        for text in ("Analysis (pid 1234)\nCall graph:\n\nBinary Images:\nimages",
                     "Analysis (pid 9876)\n  5 Thread_1\n"):
            with self.subTest(text=text), tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary)
                sample, _ = self.start(root)
                (root / "server.sample.txt").write_text(text)
                with self.assertRaisesRegex(ValueError, "server sample"):
                    sample.finish()
                self.assertFalse(json.loads((root / "server-sample.json").read_text())["retained"])
    def test_hung_recorder_is_killed_by_its_owned_popen_not_the_target(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            sample, _ = self.start(root)
            self.recorder.wait.side_effect = [subprocess.TimeoutExpired("sample", 10), -9]
            with self.assertRaisesRegex(ValueError, "server sample"):
                sample.finish()
            self.recorder.kill.assert_called_once_with()
            self.assertEqual(self.recorder.wait.call_args.kwargs, {"timeout": 10})
            self.server.kill.assert_not_called()
            self.server.terminate.assert_not_called()

    def test_cleanup_finishes_recorder_even_when_server_shutdown_fails(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            lane = qualify.Qualification(root, root, root, root)
            lane.server_sampler = Mock()
            lane.stop_server = Mock(side_effect=OSError("server shutdown failed"))
            with self.assertRaisesRegex(ValueError, "server cleanup"):
                lane.cleanup()
            lane.server_sampler.finish.assert_called_once_with()

    def test_sampling_finishes_before_normal_server_shutdown(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            lane = qualify.Qualification(root, root, root, root)
            sequence = []
            lane.server_sampler = Mock()
            lane.server_sampler.finish.side_effect = lambda: sequence.append("sample")
            lane.stop_server = Mock(side_effect=lambda: sequence.append("server"))
            lane.cleanup()
            self.assertEqual(sequence, ["sample", "server"])

    def test_finalization_uses_only_the_remaining_spawn_bound(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            sample, _ = self.start(root)
            (root / "server.sample.txt").write_text("Analysis (pid 1234)\n  5 Thread_1\n")
            with patch.object(self.module.time, "monotonic", return_value=sample.started + 175):
                sample.finish()
            self.recorder.wait.assert_called_once_with(timeout=5)

    def test_sampler_failure_does_not_skip_owned_simulator_deletion(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            lane = qualify.Qualification(root, root, root, root)
            lane.server_sampler = Mock()
            lane.server_sampler.finish.side_effect = ValueError("server sample failed")
            lane.stop_server = Mock()
            lane.udid = "EXACT-OWNED"
            lane.cleanup_simulator = Mock(return_value=[])
            with self.assertRaisesRegex(ValueError, "server sample"):
                lane.cleanup()
            lane.cleanup_simulator.assert_called_once_with()
            lane.stop_server.assert_called_once_with()

    def test_capture_cleanup_failure_never_replaces_the_original_native_failure(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            app = root / "App"
            app.mkdir()
            info = build.bundle_plist(build.preview_identity("1.0"), True, [])
            (app / "Info.plist").write_bytes(plistlib.dumps(info))
            with patch.object(qualify, "Qualification") as constructor:
                lane = constructor.return_value
                lane.launch.side_effect = ValueError("original enrollment deadline")
                lane.cleanup.side_effect = ValueError("server sample unavailable")
                with self.assertRaisesRegex(ValueError, "original enrollment deadline"):
                    qualify.qualify(app, root / "phux", root / "out")
                lane.cleanup.assert_called_once_with()


if __name__ == "__main__":
    unittest.main()
