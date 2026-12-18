"""Run from examples/agents: python3 -m unittest discover -s tests."""
import io
import json
import unittest
from contextlib import redirect_stderr

from fleet_summary import STATES, leaf, merge, records


def sample(name, warnings=False):
    return leaf(name, "r1", {"schema_version": 1, "agents": [
        {"state": "blocked", "title": "private"}, {"state": "unknown"}
    ]}, warnings)


class SummaryTest(unittest.TestCase):
    def test_incomplete_branch_survives_reduction(self):
        with redirect_stderr(io.StringIO()):
            west = merge("west", "r1", ["a", "b"], [json.dumps(sample("a"))])
        root = merge("root", "r1", ["west", "east"], map(json.dumps, [west, sample("east")]))
        self.assertTrue(root["partial"])
        self.assertTrue(sample("degraded", True)["partial"])
        self.assertEqual(root["leaves"], 2)
        self.assertEqual(root["states"]["blocked"], 2)
        self.assertNotIn("private", json.dumps(root))

    def test_stale_duplicate_unexpected_and_invalid(self):
        row = sample("a")
        for rows in ([row, row], [sample("b")], [dict(row, round="old")],
                     [dict(row, leaves=True)], [dict(row, states=dict(row["states"], idle=-1))]):
            with self.assertRaises((KeyError, ValueError)):
                merge("root", "r1", ["a"], map(json.dumps, rows))
        with self.assertRaises(ValueError):
            list(records(io.BytesIO(b"x" * 4097)))

    def test_ten_million_synthetic_pane_observations(self):
        # 100 regions x 100 independent inventories x 1,000 pane rows.
        # Keep one inventory and one level's worth of child names in memory.
        names = [str(i) for i in range(100)]
        inventory = {"schema_version": 1, "agents": [{"state": s} for s in STATES] * 200}

        def region(name):
            rows = (json.dumps(leaf(child, "r1", inventory)) for child in names)
            return json.dumps(merge("region-" + name, "r1", names, rows))

        root = merge("root", "r1", ["region-" + n for n in names], map(region, names))
        self.assertEqual(root["states"], dict.fromkeys(STATES, 2_000_000))
        self.assertEqual(root["leaves"], 10_000)
        self.assertFalse(root["partial"])
