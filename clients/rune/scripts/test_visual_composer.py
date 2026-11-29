"""Composer inventory contracts only; no header fixtures are GPU evidence."""
from pathlib import Path
import unittest

import visual_review as review


class ComposerInventory(unittest.TestCase):
    def test_composer_matrix_keeps_pending_receipts_large_text_and_keyboard_sizes(self):
        inventory = {path: geometry for path, geometry in review.required_inventory().items()
                     if path.startswith("navigation/composer-")}
        self.assertEqual(len(inventory), 80)
        self.assertEqual(set(inventory.values()),
                         {(393, 852, 2), (320, 568, 2), (393, 480, 2), (320, 340, 2)})
        for state in ("empty", "draft", "sending", "unknown", "delivered"):
            self.assertEqual(sum(f"-{state}-" in path for path in inventory), 16)
        for path in inventory:
            self.assertEqual(review.exporter_for("navigation", Path(path).stem),
                             "phone_composer_visual_review_frames")


if __name__ == "__main__":
    unittest.main()
