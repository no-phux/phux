"""Real OS lifecycle actions stay bounded and require fresh app receipts."""
import importlib.util
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock, call, patch

path = Path(__file__).resolve().parents[1] / "ios/qualify.py"
spec = importlib.util.spec_from_file_location("ios_lifecycle_qualify", path)
qualify = importlib.util.module_from_spec(spec)
spec.loader.exec_module(qualify)

FOREGROUND = "14184184-1111-2222-3333-444444444444"


class LifecycleTests(unittest.TestCase):
    def lane(self, root):
        out, documents = root / "out", root / "Documents"
        out.mkdir()
        documents.mkdir()
        lane = qualify.Qualification(root / "Phux Rune.app", root / "phux", out, root)
        lane.udid = "OWNED-SIMULATOR"
        lane.require_alive = Mock()
        return lane, documents

    def launcher(self, documents, resumed_frames=8, marker=True):
        def launch(*args, **_):
            self.assertEqual(args[:2], ("launch", "OWNED-SIMULATOR"))
            if args[2] == "com.apple.springboard":
                source = documents / "rune-background.json"
                self.assertFalse(source.exists(), "stale background receipt must be removed")
                source.write_text(json.dumps({"schema": 1, "background_frames": 7, "foreground_marker": FOREGROUND}))
            else:
                self.assertEqual(args[2], qualify.BUNDLE_ID)
                foreground = documents / "rune-foreground.json"
                self.assertFalse(foreground.exists(), "stale foreground receipt must be removed")
                foreground.write_text(json.dumps({"schema": 1, "foreground_marker": FOREGROUND, "input_through_native": True}))
                source = documents / "rune-lifecycle.json"
                self.assertFalse(source.exists(), "stale resume receipt must be removed")
                source.write_text(json.dumps({"schema": 1, "background_frames": 7,
                                              "resumed_frames": resumed_frames, "marker_seen": marker,
                                              "foreground_marker": FOREGROUND}))
            return ""
        return launch

    def test_cycle_uses_running_home_and_requires_fresh_receipts_for_each_process(self):
        for prefix in ("", "resume-"):
            with self.subTest(prefix=prefix), tempfile.TemporaryDirectory() as temporary:
                lane, documents = self.lane(Path(temporary))
                for name in ("rune-background.json", "rune-foreground.json", "rune-lifecycle.json"):
                    (documents / name).write_text('{"stale":true}')
                lane.simctl = Mock(side_effect=self.launcher(documents))
                lane.cycle_scene(documents, 123, prefix)
                self.assertEqual(lane.simctl.call_args_list, [
                    call("launch", "OWNED-SIMULATOR", "com.apple.springboard",
                         attempts=qualify.QUERY_ATTEMPTS),
                    call("launch", "OWNED-SIMULATOR", qualify.BUNDLE_ID),
                ])
                lane.require_alive.assert_called_once_with(123)
                background = json.loads((lane.out / (prefix + "rune-background.json")).read_text())
                resumed = json.loads((lane.out / (prefix + "rune-lifecycle.json")).read_text())
                self.assertEqual(background["background_frames"], 7)
                self.assertEqual(resumed["resumed_frames"], 8)
                self.assertIs(resumed["marker_seen"], True)

    def test_home_without_real_background_acknowledgement_still_fails_within_existing_budget(self):
        with tempfile.TemporaryDirectory() as temporary:
            lane, documents = self.lane(Path(temporary))
            (documents / "rune-background.json").write_text('{"background_frames":7}')
            lane.simctl = Mock(return_value="")
            with patch.object(qualify.time, "monotonic", side_effect=[0, 1, 31]), \
                    self.assertRaisesRegex(TimeoutError, "acknowledge OS backgrounding"):
                lane.cycle_scene(documents, 123)
            self.assertFalse((documents / "rune-background.json").exists())
            lane.simctl.assert_called_once_with("launch", "OWNED-SIMULATOR", "com.apple.springboard",
                                                attempts=qualify.QUERY_ATTEMPTS)
            lane.require_alive.assert_called_once_with(123)

    def test_resume_still_requires_the_marker_and_an_advanced_presented_frame(self):
        for frames, marker in ((7, True), (8, False)):
            with self.subTest(frames=frames, marker=marker), tempfile.TemporaryDirectory() as temporary:
                lane, documents = self.lane(Path(temporary))
                lane.simctl = Mock(side_effect=self.launcher(documents, frames, marker))
                with self.assertRaisesRegex(ValueError, "same live terminal"):
                    lane.cycle_scene(documents, 123)
                self.assertFalse((lane.out / "rune-lifecycle.json").exists())

    def test_foreground_input_must_acknowledge_this_cycle(self):
        with tempfile.TemporaryDirectory() as temporary:
            lane, documents = self.lane(Path(temporary))
            launch = self.launcher(documents)
            def stale(*args, **kwargs):
                launch(*args, **kwargs)
                if args[2] == qualify.BUNDLE_ID:
                    (documents / "rune-foreground.json").write_text(json.dumps({
                        "schema": 1, "foreground_marker": FOREGROUND.replace("1", "2"), "input_through_native": True}))
            lane.simctl = Mock(side_effect=stale)
            with self.assertRaisesRegex(ValueError, "no native input"):
                lane.cycle_scene(documents, 123)

    def test_foreground_without_a_new_presented_frame_receipt_times_out(self):
        with tempfile.TemporaryDirectory() as temporary:
            lane, documents = self.lane(Path(temporary))
            (documents / "rune-lifecycle.json").write_text('{"stale":true}')
            def launch(*args, **_):
                if args[-1] == "com.apple.springboard":
                    (documents / "rune-background.json").write_text(json.dumps({
                        "schema": 1, "background_frames": 7, "foreground_marker": FOREGROUND}))
                else:
                    (documents / "rune-foreground.json").write_text(json.dumps({"schema": 1, "foreground_marker": FOREGROUND,
                                                                                 "input_through_native": True}))
                return ""
            lane.simctl = Mock(side_effect=launch)
            with patch.object(qualify.time, "monotonic", side_effect=[0, 1, 2, 3, 33]), \
                    self.assertRaisesRegex(TimeoutError, "no presented frame"):
                lane.cycle_scene(documents, 123)
            self.assertEqual(lane.simctl.call_count, 2)
            self.assertEqual(lane.require_alive.call_count, 2)
            self.assertFalse((documents / "rune-lifecycle.json").exists())
            self.assertFalse((lane.out / "rune-lifecycle.json").exists())

    def assert_cycle_invalid(self, background, resumed):
        for prefix in ("", "resume-"):
            with self.subTest(prefix=prefix), tempfile.TemporaryDirectory() as temporary:
                lane, documents = self.lane(Path(temporary))

                def launch(*args, **_):
                    value = background if args[2] == "com.apple.springboard" else resumed
                    name = "rune-background.json" if args[2] == "com.apple.springboard" else "rune-lifecycle.json"
                    if args[2] != "com.apple.springboard":
                        (documents / "rune-foreground.json").write_text(json.dumps({
                            "schema": 1, "foreground_marker": FOREGROUND, "input_through_native": True}))
                    (documents / name).write_text(json.dumps(value))

                lane.simctl = Mock(side_effect=launch)
                with self.assertRaises(ValueError):
                    lane.cycle_scene(documents, 123, prefix)
                self.assertFalse((lane.out / (prefix + "rune-lifecycle.json")).exists())

    def test_lifecycle_receipts_require_strict_schema_marker_and_positive_integer_frames(self):
        background = {"schema": 1, "background_frames": 7, "foreground_marker": FOREGROUND}
        resumed = {**background, "resumed_frames": 8, "marker_seen": True}
        for bad in (None, {}, {"schema": 99, "background_frames": 7},
                    {"schema": True, "background_frames": 7},
                    {"schema": 1, "background_frames": True},
                    {"schema": 1, "background_frames": 0}):
            with self.subTest(background=bad):
                self.assert_cycle_invalid(bad, resumed)
        for field, values in {
            "schema": [None, True, 99],
            "marker_seen": [None, "yes", 1, False],
            "foreground_marker": [None, "old marker", FOREGROUND.replace("1", "2")],
            "background_frames": [None, True, 0, -1, 7.0],
            "resumed_frames": [None, True, 0, -1, 7.0, 7],
        }.items():
            for bad in values:
                with self.subTest(field=field, bad=bad):
                    self.assert_cycle_invalid(background, {**resumed, field: bad})

    def test_lifecycle_baseline_must_match_the_fresh_background_receipt(self):
        self.assert_cycle_invalid({"schema": 1, "background_frames": 100, "foreground_marker": FOREGROUND},
                                  {"schema": 1, "background_frames": 1,
                                   "resumed_frames": 2, "marker_seen": True, "foreground_marker": FOREGROUND})


if __name__ == "__main__":
    unittest.main()
