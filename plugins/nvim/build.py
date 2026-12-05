#!/usr/bin/env python3
"""Build outside the package; publish ONLY Cargo's reported regular executable."""
import json
import os
import shutil
import stat
import subprocess
import tempfile
from pathlib import Path


def build():
    root = Path(__file__).resolve().parent
    # A unique external target also works with cargo/mbx wrappers that relocate
    # artifacts. Never infer an executable path from CARGO_TARGET_DIR.
    with tempfile.TemporaryDirectory(prefix="phux-nvim-build-") as cache:
        env = dict(os.environ, CARGO_TARGET_DIR=cache)
        result = subprocess.run(
            ["cargo", "build", "--release", "--locked", "--message-format=json"],
            cwd=root, env=env, stdout=subprocess.PIPE, text=True, check=True,
        )
        artifacts = [json.loads(line) for line in result.stdout.splitlines()]
        paths = [Path(a["executable"]) for a in artifacts
                 if a.get("reason") == "compiler-artifact"
                 and a.get("target", {}).get("name") == "phux-nvim"
                 and a.get("executable")]
        if len(paths) != 1:
            raise RuntimeError("Cargo did not report exactly one phux-nvim executable")
        source = paths[0].resolve(strict=True)
        if not stat.S_ISREG(source.stat().st_mode) or not os.access(source, os.X_OK):
            raise RuntimeError("Cargo artifact is not a regular executable")
        destination = root / "bin"
        destination.mkdir(exist_ok=True)
        # Dereference only the reported executable, not a target tree or cache.
        with tempfile.NamedTemporaryFile(dir=destination, delete=False) as staged:
            name = Path(staged.name)
        try:
            shutil.copy2(source, name, follow_symlinks=True)
            name.replace(destination / "phux-nvim")
        finally:
            name.unlink(missing_ok=True)


if __name__ == "__main__":
    build()
