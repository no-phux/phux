"""Find matrix accounting, not image or native-input acceptance."""
import unittest

import visual_review as review
from visual_navigation import zoomed_geometry


class FindInventory(unittest.TestCase):
    def test_find_retains_query_status_and_final_keyboard_target(self):
        cases = review.required_inventory()
        selected = {}
        for state in ("empty", "matching", "no-match", "recovery-focused", "done-focused"):
            for theme in ("dark", "light"):
                for large in ("false", "true"):
                    for width, height, phone, native in (
                        (320, 568, "true", "false"), (393, 852, "true", "false"),
                        (320, 478, "true", "true"), (393, 759, "true", "true"),
                        (320, 340, "true", "true"), (393, 480, "true", "true"),
                        (640, 360, "false", "false"), (1100, 720, "false", "false"),
                    ):
                        stem = (f"terminal-find-{state}-{theme}-large-{large}-phone-{phone}-"
                                f"native-{native}-{width}x{height}-2x-{width * 2}")
                        geometry = (zoomed_geometry(width, height, 2)
                                    if phone == "false" and large == "true"
                                    else (width, height, 2))
                        selected[f"navigation/{stem}.png"] = geometry
                        self.assertEqual(cases[f"navigation/{stem}.png"], geometry)
                        self.assertEqual(review.exporter_for("navigation", stem),
                                         "terminal_find_visual_review_frames")
        self.assertEqual(len(selected), 160)


if __name__ == "__main__":
    unittest.main()
