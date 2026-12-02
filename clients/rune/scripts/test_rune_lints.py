"""Rune's lint policy is the root workspace's, plus a short, reasoned list."""

import tomllib
import unittest
from pathlib import Path

RUNE = Path(__file__).resolve().parents[1]
REPO = RUNE.parents[1]

# Rune's departures from the root `[workspace.lints]`. Each one must carry
# a comment in clients/rune/Cargo.toml saying why.
EXCEPTIONS = {
    "rust": {"unsafe_code": "deny"},
    "clippy": {
        "suboptimal_flops": "allow",
        "cast_precision_loss": "allow",
        "many_single_char_names": "allow",
    },
}


def load(path):
    return tomllib.loads(path.read_text(encoding="utf-8"))


def commented(lines, key):
    """Whether the line above `key = ...` is a `#` comment."""
    for above, line in zip(lines, lines[1:]):
        if line.split("=", 1)[0].strip() == key:
            return above.strip().startswith("#")
    return False


class Lints(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.root = load(REPO / "Cargo.toml")["workspace"]["lints"]
        text = (RUNE / "Cargo.toml").read_text(encoding="utf-8")
        cls.rune = tomllib.loads(text)["lints"]
        cls.lines = text.splitlines()

    def test_every_root_lint_has_the_same_level_in_rune(self):
        for group, lints in self.root.items():
            for key, level in lints.items():
                if key in EXCEPTIONS.get(group, {}):
                    continue
                with self.subTest(group=group, lint=key):
                    self.assertEqual(self.rune.get(group, {}).get(key), level)

    def test_rune_adds_nothing_outside_the_exception_list(self):
        for group, lints in self.rune.items():
            for key in lints:
                with self.subTest(group=group, lint=key):
                    self.assertTrue(
                        key in self.root.get(group, {}) or key in EXCEPTIONS.get(group, {}),
                        f"{group}.{key} is neither a root lint nor a listed exception",
                    )

    def test_each_exception_is_set_and_explained(self):
        for group, lints in EXCEPTIONS.items():
            for key, level in lints.items():
                with self.subTest(group=group, lint=key):
                    self.assertEqual(self.rune.get(group, {}).get(key), level)
                    self.assertNotEqual(self.root.get(group, {}).get(key), level, "not an exception")
                    self.assertTrue(commented(self.lines, key), f"{key} needs a reason comment")


if __name__ == "__main__":
    unittest.main()
