"""Success requires every raw injection to follow readiness on its own attempt."""
import json
import plistlib
import tempfile
from pathlib import Path
import unittest
from unittest.mock import Mock, patch

import test_ios_diagnostics as fixtures
from test_ios_diagnostics import diagnostics, trace_bytes


def with_events(events):
    rows = [json.loads(line) for line in trace_bytes().splitlines()]
    for index, (phase, connection, attempt) in enumerate(events, start=len(rows)):
        rows.append({"connection": connection, "attempt": attempt, "elapsed_ms": index,
                     "process_elapsed_ms": index, "phase": phase})
    return b"".join(json.dumps(row).encode() + b"\n" for row in rows)


class InputSequenceTests(unittest.TestCase):
    def test_success_rejects_absent_pre_ready_wrong_attempt_and_refused_input(self):
        variants = [
            [],
            [("input_injected", 1, 1)],
            [("input_injected", 1, 1), ("input_ready", 1, 1), ("input_injected", 1, 1)],
            [("input_refused", 1, 1), ("input_ready", 1, 1), ("input_injected", 1, 1)],
            [("input_ready", 1, 1), ("attempt_started", 2, 1), ("input_injected", 2, 1)],
            [("input_ready", 1, 1), ("attempt_started", 1, 2), ("input_injected", 1, 2)],
        ]
        for events in variants:
            data = with_events(events)
            with self.subTest(events=events):
                diagnostics.validate_trace(data)  # Failure capture remains available.
                with self.assertRaises(ValueError):
                    diagnostics.validate_trace(data, require_ready=True)

    def test_same_attempt_readiness_covers_command_and_enter_with_equal_times(self):
        data = with_events([("input_ready", 1, 1), ("input_injected", 1, 1),
                            ("nudge_requested", 1, 1), ("input_injected", 1, 1)])
        rows = [json.loads(line) for line in data.splitlines()]
        for row in rows[-4:]:
            row["elapsed_ms"] = row["process_elapsed_ms"] = len(rows)
        data = b"".join(json.dumps(row).encode() + b"\n" for row in rows)
        self.assertEqual(diagnostics.validate_trace(data, require_ready=True)["events"], len(rows))

    def test_retained_integrity_cannot_override_missing_input_semantics(self):
        with tempfile.TemporaryDirectory() as temporary:
            fixture = fixtures.ConnectionDiagnostics()
            lane = fixture.lane(Path(temporary))
            fixture.seed(lane)
            data = trace_bytes()
            (lane.documents / "rune-connection-diagnostics.jsonl").write_bytes(data)
            (lane.documents / "rune-connection-diagnostics.status.json").write_text(
                json.dumps({"complete": True, "failed": False, "events": len(data.splitlines())}))
            status = lane.preserve_connection_diagnostics()
            self.assertEqual(status["files"][0]["status"], "invalid")
            self.assertEqual((lane.out / "rune-connection-diagnostics.jsonl").read_bytes(), data)
            with self.assertRaises(ValueError):
                lane.require_connection_diagnostics()

    def test_driver_cannot_finish_success_with_inventory_only_input_evidence(self):
        with tempfile.TemporaryDirectory() as temporary:
            fixture = fixtures.ConnectionDiagnostics()
            lane = fixture.lane(Path(temporary))
            fixture.seed(lane)
            data = trace_bytes()
            (lane.documents / "rune-connection-diagnostics.jsonl").write_bytes(data)
            (lane.documents / "rune-connection-diagnostics.status.json").write_text(
                json.dumps({"complete": True, "failed": False, "events": len(data.splitlines())}))
            lane.app.mkdir()
            (lane.app / "Info.plist").write_bytes(plistlib.dumps({
                "CFBundleIdentifier": fixtures.qualify.BUNDLE_ID,
                "CFBundleSupportedPlatforms": ["iPhoneSimulator"],
            }))
            lane.phux.write_bytes(b"inert fixture, never executed")
            lane.start_server = Mock(return_value="inert-owned-socket")
            lane.create_simulator = Mock()
            lane.launch = Mock(return_value=123)
            lane.collect_report = Mock(return_value={})
            lane.qualify_glass = Mock()
            lane.resume_identity = Mock(return_value={})
            lane.cleanup = Mock(side_effect=lane.preserve_connection_diagnostics)
            lane.emit_input_order = Mock()
            with patch.object(fixtures.qualify, "Qualification", return_value=lane), \
                    self.assertRaisesRegex(ValueError, "diagnostics incomplete"):
                fixtures.qualify.qualify(lane.app, lane.phux, lane.out)
            lane.cleanup.assert_called_once_with()
            lane.emit_input_order.assert_not_called()


if __name__ == "__main__":
    unittest.main()
