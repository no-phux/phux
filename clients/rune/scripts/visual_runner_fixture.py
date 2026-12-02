"""Header-only fake Cargo for runner unit tests, NEVER visual review evidence."""
import json
import os
from pathlib import Path
import struct
import sys

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path.cwd() / "scripts"))
import visual_review as review

assert sys.argv[1:] == ["test", "--locked", "--lib", "visual_review_frames",
                        "--", "--nocapture", "--test-threads=1"]
assert not any(key.startswith(("PHUX_", "SIMCTL_CHILD_PHUX_")) for key in os.environ)
assert Path.cwd().name == "rune"
root = Path(os.environ["RUNE_SNAP_DIR"])
preferences = Path(os.environ["RUNE_PREFS_DIR"])
assert preferences == root / "prefs"
assert preferences.is_dir()
# Simulate a preference write only to qualify runner isolation, never rendering.
(preferences / "runner-fixture.json").write_text('{"fixture": true}\n')
# A family outside the review, as the galleries paint, is never packaged.
(root / "gallery").mkdir()
(root / "gallery/unpackaged.png").write_bytes(b"not a reviewed frame")
for relative, (width, height, scale) in review.required_inventory().items():
    path = root / relative
    path.parent.mkdir(exist_ok=True)
    pixels = [round(width * scale), round(height * scale)]
    path.write_bytes(struct.pack(">8sI4sIIBBBBBI", b"\x89PNG\r\n\x1a\n",
                                13, b"IHDR", *pixels, 8, 6, 0, 0, 0, 0))
    tree = {
        "schema": 1, "projection": "test fixture", "viewport": [width, height],
        "scale": scale, "pixels": pixels,
        "scenario": "exported fixture", "theme": "dark",
        "elements": [{"path": "root"}], "accessibility": {},
    }
    if path.stem.startswith(review.MOTION_STEMS):
        frames = review.motion_frames(path.stem)
        stage = next(stage for stage in frames if path.stem.endswith(f"-{stage}"))
        scenario = path.stem[:-(len(stage) + 1)]
        tree["scenario"] = scenario
        frame = frames[stage]
        path.with_suffix(".motion.json").write_text(json.dumps({
            "schema": 1, "scenario": scenario, "stage": stage,
            "frame": frame, "elapsed_ms": frame * 1000.0 / 60.0,
        }))
    path.with_suffix(".json").write_text(json.dumps(tree))
print("running 1 test")
print("test result: ok. 1 passed")
