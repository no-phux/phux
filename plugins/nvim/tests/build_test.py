#!/usr/bin/env python3
"""Fake Cargo's compiler-artifact JSON, not its executable path convention."""
import json
import os
import shutil
import stat
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path


class BuildTest(unittest.TestCase):
    def test_only_reported_executable_is_dereferenced_and_target_is_external(self):
        with tempfile.TemporaryDirectory(prefix="pn-build-test-") as temp:
            work = Path(temp)
            package = work / "package"
            package.mkdir()
            shutil.copy2(Path(__file__).resolve().parent.parent / "build.py", package)
            source = work / "relocated-artifact"
            source.write_text("#!/bin/sh\necho artifact\n")
            source.chmod(0o755)
            link = work / "wrapped-executable"
            link.symlink_to(source)
            shim = work / "shim"
            shim.mkdir()
            cargo = shim / "cargo"
            cargo.write_text(f"#!{sys.executable}\n" +
                             "import json,os,pathlib\n" +
                             "pathlib.Path(os.environ['RECORD']).write_text(json.dumps(dict(os.environ)))\n" +
                             "print(json.dumps({'reason':'compiler-artifact','target':{'name':'phux-nvim'},'executable':os.environ['ARTIFACT']}))\n")
            cargo.chmod(0o755)
            record = work / "environment.json"
            env = dict(os.environ, PATH=str(shim) + ":" + os.environ["PATH"],
                       ARTIFACT=str(link), RECORD=str(record),
                       PHUX_PLUGIN_ROOT=str(package), PHUX_PLUGIN_STATE=str(work / "state"))
            subprocess.run([sys.executable, package / "build.py"], env=env, check=True)
            binary = package / "bin/phux-nvim"
            self.assertFalse(binary.is_symlink())
            self.assertTrue(stat.S_ISREG(binary.stat().st_mode))
            self.assertEqual(binary.read_bytes(), source.read_bytes())
            self.assertTrue(os.access(binary, os.X_OK))
            observed = json.loads(record.read_text())
            target = Path(observed["CARGO_TARGET_DIR"])
            self.assertFalse(target.is_relative_to(package))
            self.assertFalse(target.exists(), "external scratch target was not removed")
            self.assertEqual(observed["PHUX_PLUGIN_ROOT"], str(package))
            self.assertEqual(observed["PHUX_PLUGIN_STATE"], str(work / "state"))
            self.assertFalse(any(p.is_symlink() for p in package.rglob("*")))
            self.assertFalse((package / "target").exists())


if __name__ == "__main__":
    unittest.main()
