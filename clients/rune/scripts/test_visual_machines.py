"""Machines inventory and exporter dispatch, not renderer approval."""
from itertools import product
from pathlib import Path
import unittest

import visual_review as review


class MachineColourInventory(unittest.TestCase):
    def test_setup_matrix_keeps_empty_ready_and_pending_fields(self):
        cases = review.machine_setup_inventory()
        self.assertEqual(len(cases), 36)
        for (form, width, height, scale), theme, state in product(
            (("desktop", 1100, 720, 1), ("desktop-min", 640, 360, 1),
             ("phone", 393, 852, 1), ("small", 320, 568, 1),
             ("native-keyboard", 393, 480, 2), ("native-small-keyboard", 320, 340, 2)),
            review.THEMES, ("empty", "ready", "pending"),
        ):
            path = f"settings/machine-setup-{form}-{state}-{theme}-{scale}x.png"
            self.assertEqual(cases[path], (width, height, scale))
            self.assertEqual(review.exporter_for("settings", Path(path).stem),
                             "machine_setup_visual_review_frames")

    def test_matrix_keeps_keyboard_large_text_and_focus(self):
        cases = review.machine_colour_inventory()
        self.assertEqual(len(cases), 72)
        for form in ("phone", "small"):
            for state in ("ordinary", "large", "keyboard", "large-keyboard"):
                for theme in review.THEMES:
                    for scale in (1, 2):
                        stem = f"settings/machine-colour-{form}-{state}-{theme}-{scale}x"
                        self.assertIn(f"{stem}.png", cases)
                        self.assertIn(f"{stem}-focused.png", cases)

    def test_colour_dispatch_and_existing_inventory_are_preserved(self):
        cases = review.machine_colour_inventory()
        self.assertEqual(len(cases), 72)
        for (form, width, height, scale), theme, focus in product(
            (("desktop", 1100, 720, 1), ("desktop-min", 640, 360, 1),
             ("phone", 393, 852, 1), ("small", 320, 568, 1),
             ("phone", 393, 852, 2), ("small", 320, 568, 2)),
            ("dark", "light"), ("", "-focused"),
        ):
            states = ("ordinary",) if form.startswith("desktop") else (
                "ordinary", "large", "keyboard", "large-keyboard")
            for state in states:
                path = f"settings/machine-colour-{form}-{state}-{theme}-{scale}x{focus}.png"
                self.assertEqual(cases[path], (width, height, scale))
        self.assertEqual(
            review.exporter_for("settings", "machine-colour-small-large-keyboard-light-2x-focused"),
            "machine_colour_visual_review_frames")
        for path in cases:
            self.assertEqual(review.exporter_for("settings", Path(path).stem),
                             "machine_colour_visual_review_frames")

    def test_retry_matrix_keeps_full_reduced_and_confirmation_cases(self):
        cases = review.machine_retry_inventory()
        self.assertEqual(len(cases), 112)
        for (width, height, native), theme, large in product(
            ((320, 568, "false"), (393, 852, "false"),
             (320, 340, "true"), (393, 480, "true")),
            ("light", "dark"), ("false", "true"),
        ):
            prefix = (f"settings/machine-retry-{width}x{height}-native-{native}-{theme}"
                      f"-large-{large}-remote-")
            self.assertEqual(cases[f"{prefix}false-2x-focused.png"], (width, height, 2))
            self.assertEqual(cases[f"{prefix}true-2x-remove.png"], (width, height, 2))
            self.assertEqual(cases[f"{prefix}true-2x-confirm.png"], (width, height, 2))
            self.assertEqual(cases[f"{prefix}true-2x-keep.png"], (width, height, 2))
            self.assertNotIn(f"{prefix}false-2x-remove.png", cases)
        for path in cases:
            self.assertEqual(review.exporter_for("settings", Path(path).stem),
                             "machine_retry_visual_review_frames")


if __name__ == "__main__":
    unittest.main()
