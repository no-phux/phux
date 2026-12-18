"""Exercise the scheduler with the real offline phux fleet commands."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import unittest


AGENTS = Path(__file__).resolve().parents[1]
PHUX = shutil.which(os.environ.get("PHUX", str(AGENTS.parents[1] / "target/debug/phux")))
WEST = "aebagbafaydqqcikbmga2dqpca"
EAST = "bebagbafaydqqcikbmga2dqpca"
WORK = [digit * 32 for digit in "cabde"]


@unittest.skipUnless(PHUX, "set PHUX or build target/debug/phux")
class FleetScheduleTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.key = self.root / "issuer.key"
        self.outbox = self.root / "batch"
        self.expires = int(time.time()) + 600
        self.inventory = [
            {"target": WEST, "profile": "worker", "slots": 3},
            {"target": EAST, "profile": "worker", "slots": 1},
        ]
        public = subprocess.check_output([PHUX, "fleet", "keygen", "--key", self.key])
        self.public_key = json.loads(public)["public_key"]

    def schedule(self, operations, raw_inventory=None):
        inventory = self.root / "inventory.json"
        inventory.write_text(raw_inventory if raw_inventory is not None else json.dumps(self.inventory))
        return subprocess.run(
            [sys.executable, AGENTS / "fleet_schedule.py", "--key", self.key,
             "--issuer", "dispatcher", "--inventory", inventory,
             "--outbox", self.outbox, "--expires-at", str(self.expires)],
            input="\n".join(operations) + "\n", text=True, capture_output=True,
            env=dict(os.environ, PHUX=PHUX), timeout=15,
        )

    def assert_signed(self, envelope, target):
        # Recover verifies the signature before checking the empty ledger.
        policy = self.root / "policy.json"
        policy.write_text(json.dumps({
            "issuer": "dispatcher", "public_key": self.public_key,
            "target": target, "profile": "worker", "session": WEST,
            "cwd": str(self.root), "argv": ["/bin/true"], "max_age_seconds": 600,
        }))
        policy.chmod(0o600)
        ledger = self.root / "ledger"
        ledger.mkdir(mode=0o700, exist_ok=True)
        result = subprocess.run(
            [PHUX, "fleet", "recover", "--policy", policy, "--ledger", ledger],
            input=envelope, text=True, capture_output=True, timeout=5,
        )
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("could not open fleet reservation", result.stderr)

    def test_signed_round_robin_skips_exhausted_origin(self):
        result = self.schedule(WORK[:4])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.outbox.stat().st_mode & 0o777, 0o700)
        routes = dict(zip(WORK[:4], [WEST, EAST, WEST, WEST]))
        self.assertTrue((self.outbox / "READY").is_file())
        self.assertEqual({p.name for p in self.outbox.iterdir()},
                         {"READY"} | {f"{op}.json" for op in routes})
        for operation, target in routes.items():
            path = self.outbox / f"{operation}.json"
            self.assertEqual(path.stat().st_mode & 0o077, 0)
            envelope = path.read_text()
            assignment = json.loads(envelope)["assignment"]
            self.assertEqual(assignment["operation"], operation)
            self.assertEqual(assignment["target"], target)
            self.assertEqual(assignment["expires"], self.expires)
            self.assert_signed(envelope, target)

    def test_existing_batch_is_unchanged(self):
        first = self.schedule(WORK[:1])
        self.assertEqual(first.returncode, 0, first.stderr)
        before = {p.name: p.read_bytes() for p in self.outbox.iterdir()}
        self.assertNotEqual(self.schedule(WORK[1:2]).returncode, 0)
        self.assertEqual({p.name: p.read_bytes() for p in self.outbox.iterdir()}, before)

    def assert_rejected(self, operations):
        result = self.schedule(operations)
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertFalse((self.outbox / "READY").exists())

    def test_duplicate_operation(self):
        self.assert_rejected([WORK[0], WORK[1], WORK[0]])

    def test_oversubscribed(self):
        self.assert_rejected(WORK)

    def test_duplicate_target(self):
        self.inventory[1]["target"] = WEST
        self.assert_rejected(WORK[:1])

    def test_ambiguous_capacity(self):
        raw = json.dumps(self.inventory).replace('"slots": 3', '"slots": 1, "slots": 3')
        self.assertNotEqual(self.schedule(WORK[:1], raw).returncode, 0)
        self.assertFalse(self.outbox.exists())

    def test_mixed_profiles(self):
        self.inventory[1]["profile"] = "other"
        self.assert_rejected(WORK[:1])

    def test_slots_must_be_positive_integers(self):
        for slots in (True, 0, -1, 1.5):
            with self.subTest(slots=slots):
                self.inventory[1]["slots"] = slots
                self.assert_rejected(WORK[:1])

    def test_invalid_operation_after_valid_work(self):
        self.assert_rejected([WORK[0], "A" * 32])

    def test_signing_failure_does_not_publish_partial_batch(self):
        self.inventory[1]["target"] = "invalid"
        self.assert_rejected(WORK[:2])
        first = self.outbox / f"{WORK[0]}.json"
        self.assert_signed(first.read_text(), WEST)
