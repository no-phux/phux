import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

if __package__:
    from . import fleet
else:
    import fleet


class FleetTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory(dir=Path(__file__).parent)
        self.addCleanup(directory.cleanup)
        ssh = Path(directory.name) / "ssh"
        ssh.write_text(f"#!{sys.executable}\n" + r"""
import json, sys, time
from pathlib import Path

Path(__file__).with_suffix(".called").touch()
assert sys.argv[-3] == "--"
assert sys.argv[-1] == "/usr/local/bin/phux --socket /run/phux-ops/server.sock ls --json ops"
assert "-oBatchMode=yes" in sys.argv
print("secret diagnostic", file=sys.stderr)
host = sys.argv[-2]
if host == "phuxops@down":
    sys.exit(255)
if host == "phuxops@slow":
    time.sleep(5)
if host == "phuxops@noisy":
    print(" " * (1024 * 1024 + 1), flush=True)
    time.sleep(5)
if host == "phuxops@bad":
    sys.exit(print("secret banner"))
states = dict(dormant=0, starting=0, running=2, stopping=0, completed=0,
              failed=0, lost=0, abandoned=0, extra="secret")
session = dict(name="ops", windows=1, members=2, attached_clients=0, exec=states,
               panes=[dict(title="secret", cwd="secret")])
if host == "phuxops@wrong":
    session["name"] = "other"
if host == "phuxops@invalid":
    states["running"] = "secret"
print(json.dumps(dict(schema_version=4, sessions=[session], terminals=["@1", "@2"])))
""")
        ssh.chmod(0o700)
        self.called = ssh.with_suffix(".called")
        env = patch.dict(os.environ, PATH=directory.name)
        env.start()
        self.addCleanup(env.stop)

    def cli(self, *hosts):
        return subprocess.run([sys.executable, fleet.__file__, *hosts],
                              capture_output=True, text=True, timeout=10)

    def test_success(self):
        result = self.cli("ash-001", "ash-002")
        self.assertEqual(result.returncode, 0, result.stderr)
        rows = json.loads(result.stdout)["hosts"]
        self.assertEqual([row["host"] for row in rows], ["ash-001", "ash-002"])
        self.assertEqual([row["ops"]["members"] for row in rows], [2, 2])

    def test_partial_inventory(self):
        result = self.cli("down", "ash-001", "bad", "wrong", "invalid", "ash-001")
        self.assertEqual(result.returncode, 1)
        self.assertNotIn("secret", result.stdout + result.stderr)
        rows = json.loads(result.stdout)["hosts"]
        self.assertEqual([r["host"] for r in rows], ["down", "ash-001", "bad", "wrong", "invalid"])
        self.assertEqual(rows[0]["error"], "ssh_or_command_failed")
        self.assertEqual(rows[1]["ops"]["exec"]["running"], 2)
        self.assertEqual([r["error"] for r in rows[2:]], ["invalid_listing"] * 3)

    def test_timeout(self):
        self.assertEqual(fleet.inspect_host("slow", timeout=0.2),
                         {"host": "slow", "error": "timeout"})

    def test_oversized_listing_stops_before_timeout(self):
        self.assertEqual(fleet.inspect_host("noisy", timeout=2),
                         {"host": "noisy", "error": "invalid_listing"})

    def test_validate_all_before_ssh(self):
        for host in ("-oProxyCommand=x", "a@b", "a;b", "a b", "a\n", "127.0.0.1", "a" * 64):
            with self.subTest(host=host):
                self.assertEqual(self.cli("ash-001", "--", host).returncode, 2)
                self.assertFalse(self.called.exists())


if __name__ == "__main__":
    unittest.main()
