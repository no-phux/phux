"""Maintained action-name cases; inventory tests, never renderer acceptance."""
import unittest

import visual_review as review


class ActionInventory(unittest.TestCase):
    def test_actions_matrix_keeps_complete_names_focus_bottom_and_disabled(self):
        cases = review.required_inventory()
        self.assertEqual(review.exporter_for("navigation", "actions-dark-320"),
                         "session_browser_renders_realistic_dark_light_and_search_states")
        selected = {}
        for state in ("top", "find", "rename", "machine", "news", "close", "back", "bottom", "disabled"):
            for theme in ("dark", "light"):
                for text in ("standard", "ax5"):
                    for width, height, native in (
                        (320, 568, "false"), (393, 852, "false"),
                        (320, 478, "true"), (393, 759, "true"),
                        (320, 340, "true"), (393, 480, "true"),
                    ):
                        stem = (f"actions-{state}-{theme}-{text}-native-{native}-"
                                f"{width}x{height}-2x-{width * 2}")
                        selected[f"navigation/{stem}.png"] = (width, height, 2)
                        self.assertEqual(cases[f"navigation/{stem}.png"], (width, height, 2))
                        self.assertEqual(review.exporter_for("navigation", stem),
                                         "phone_actions_visual_review_frames")
        self.assertEqual(len(selected), 216)


if __name__ == "__main__":
    unittest.main()
