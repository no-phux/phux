"""Every Rune pin agrees, in the manifest and the lockfile.

Git dependencies don't inherit Rune's workspace patches, so the client
repeats them under `[patch.crates-io]`; a bump that misses one links two
Rune revisions. The upstream follower bumps by editing these entries and
running `cargo update -p rune`; this test is what keeps that honest.
"""

import tomllib
import unittest
from pathlib import Path

RUNE = Path(__file__).resolve().parents[1]
UPSTREAM = "https://github.com/anomalyco/rune"

# Direct Rune crates and the crates.io patches Rune's own workspace applies.
DIRECT = {"rune", "rune-notify", "rune-perf", "rune-kit"}
PATCHES = {"winit", "sctk-adwaita", "parley_engine", "wgpu-hal",
           "accesskit_windows", "accesskit_macos"}
# Retired: Rune folded it into `rune`. Reintroducing it links a second copy.
REMOVED = {"rune-mac"}

# Hold: upstream #1550 (a7eefe09a6cb, the commit after this one) scopes modals
# strictly, which makes the phone's sibling keyboard/accessory inert and changes
# nested focus-return lifetimes. Moving past it needs an ownership adaptation
# that keeps modal lifetimes, background scroll/focus identity and the
# keyboard/accessory layout while input stays out of the terminals; exempting
# siblings, dispatching around inert controls, or a fake popover is not one.
# Delete this hold in the PR that lands that adaptation.
HELD_AT = "d16ece223d6b86c4ab5ee4e95819ed9e511c181d"


def git_entries(table, found=None):
    """Every `name = { git = ... }` entry, at any depth (target tables too)."""
    found = {} if found is None else found
    for name, value in table.items():
        if isinstance(value, dict):
            if "git" in value:
                found.setdefault(name, []).append(value)
            else:
                git_entries(value, found)
    return found


class RunePins(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.manifest = tomllib.loads((RUNE / "Cargo.toml").read_text(encoding="utf-8"))
        cls.lock = tomllib.loads((RUNE / "Cargo.lock").read_text(encoding="utf-8"))
        cls.entries = {name: specs for name, specs in git_entries(cls.manifest).items()
                       if any(spec["git"] == UPSTREAM for spec in specs)}

    def manifest_revs(self):
        return {spec.get("rev") for specs in self.entries.values() for spec in specs}

    def test_manifest_pins_exactly_the_expected_crates(self):
        self.assertEqual(set(self.entries), DIRECT | PATCHES)
        self.assertEqual(set(self.manifest.get("patch", {}).get("crates-io", {})) & PATCHES,
                         PATCHES, "every Rune workspace patch must be repeated here")

    def test_removed_pins_never_return(self):
        lock_names = {package["name"] for package in self.lock["package"]}
        self.assertFalse(REMOVED & set(git_entries(self.manifest)))
        self.assertFalse(REMOVED & lock_names)

    def test_every_manifest_pin_is_one_immutable_rev(self):
        revs = self.manifest_revs()
        self.assertEqual(len(revs), 1, f"Rune pins disagree: {sorted(map(str, revs))}")
        (rev,) = revs
        self.assertRegex(str(rev), r"^[0-9a-f]{40}$", "pin a full commit, not a branch or tag")
        for specs in self.entries.values():
            for spec in specs:
                self.assertFalse({"branch", "tag"} & set(spec), spec)

    def test_lockfile_resolves_every_rune_crate_to_the_pin(self):
        sources = {package["source"] for package in self.lock["package"]
                   if package.get("source", "").startswith(f"git+{UPSTREAM}")}
        self.assertEqual(sources, {f"git+{UPSTREAM}?rev={rev}#{rev}" for rev in self.manifest_revs()},
                         "run `cargo update --manifest-path clients/rune/Cargo.toml -p rune`")

    def test_pin_is_held_before_strict_modal_scope(self):
        self.assertEqual(self.manifest_revs(), {HELD_AT}, HOLD_REASON)


HOLD_REASON = ("Rune is held before upstream #1550's strict modal scope; see HELD_AT in "
               "clients/rune/scripts/test_rune_pins.py for what an adaptation must keep.")


if __name__ == "__main__":
    unittest.main()
