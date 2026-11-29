"""Composer inventory contracts only; no header fixtures are GPU evidence."""
from pathlib import Path
import unittest

import visual_review as review


class ComposerInventory(unittest.TestCase):
    def test_composer_matrix_keeps_pending_receipts_large_text_and_keyboard_sizes(self):
        inventory = {path: geometry for path, geometry in review.required_inventory().items()
                     if path.startswith("navigation/composer-")}
        self.assertEqual(len(inventory), 112)
        self.assertEqual(set(inventory.values()),
                         {(393, 852, 2), (320, 568, 2), (393, 480, 2), (320, 340, 2)})
        for state in ("empty", "draft", "sending", "unknown", "unknown-bottom",
                      "unknown-focused", "delivered"):
            for theme in ("light", "dark"):
                for text in ("standard", "ax5"):
                    for width, height in ((393, 852), (320, 568), (393, 480), (320, 340)):
                        self.assertIn(
                            f"navigation/composer-{theme}-{text}-{state}-{width}x{height}-2x.png",
                            inventory)
        for path in inventory:
            self.assertEqual(review.exporter_for("navigation", Path(path).stem),
                             "phone_composer_visual_review_frames")


if __name__ == "__main__":
    unittest.main()
