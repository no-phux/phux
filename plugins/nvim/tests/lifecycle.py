#!/usr/bin/env python3
"""Real external managed install/update/exact restore, keeping old Neovim live.
Uses the supplied dev CLI, private config/data/state and a real attached PTY.
"""
import hashlib
import json
import os
import shutil
import stat
import subprocess
import tempfile
import tomllib
from pathlib import Path

from attached import HERE, PHUX, Client, Proof


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def regular_package(root):
    binary = root / "bin/phux-nvim"
    assert stat.S_ISREG(binary.lstat().st_mode), binary
    assert os.access(binary, os.X_OK), binary
    assert not any(p.is_symlink() for p in root.rglob("*")), root
    assert not (root / "target").exists(), root
    return binary


def managed(proof, verb, *args):
    result = subprocess.run([PHUX, "plugin", verb, *args, "--json", "--yes"],
                            env=proof.env, capture_output=True, text=True, timeout=180, check=False)
    assert result.returncode == 0, (verb, result.stdout, result.stderr)
    print(result.stdout)
    return json.loads(result.stdout)


def make_writable(root):
    for path in [root, *root.rglob("*")]:
        path.chmod(path.stat().st_mode | stat.S_IWUSR)


def main():
    with tempfile.TemporaryDirectory(prefix="pn-lifecycle-", dir="/tmp") as work:
        proof = Proof(work)
        try:
            source = Path(work) / "source"
            shutil.copytree(HERE, source, ignore=shutil.ignore_patterns("bin", "target", "__pycache__"))
            # Test-only build instrumentation proves managed ROOT/STATE injection
            # and preserved external state; the actual binary is built unchanged.
            with (source / "build.py").open("a") as script:
                script.write("\nif __name__ == '__main__':\n"
                             "    state = Path(os.environ['PHUX_PLUGIN_STATE'])\n"
                             "    state.mkdir(parents=True, exist_ok=True)\n"
                             "    (state / 'build-root').write_text(os.environ['PHUX_PLUGIN_ROOT'])\n"
                             "    (Path(__file__).parent / 'build-state').write_text(str(state))\n")
            first = managed(proof, "install", str(source))["installed"]
            old = Path(first["dir"])
            old_bin = regular_package(old)
            old_hash = digest(old_bin)
            state = Path((old / "build-state").read_text())
            assert state.resolve().is_relative_to(Path(work).resolve()), state
            (state / "sentinel").write_text("persistent-user-state")
            proof.wait(lambda: os.path.exists(proof.sock), "managed private server ready")
            client = Client(proof.env, 36, 140)
            proof.clients.append(client)
            print("recorded managed client PID", client.pid)
            proof.pump(1)
            pane = proof.live()[0]
            proof.key(client, b"\r", .4)
            proof.key(client, f"'{old_bin}' --clean --listen '{proof.nvim}'\r".encode())
            proof.wait(lambda: os.path.exists(proof.nvim), "old managed executable starts real Neovim")
            proof.pump(.3)
            proof.key(client, b"iold-code-live\x1b")
            proof.wait(lambda: "old-code-live" in proof.phux("snapshot", pane), "old code edits before update")
            main_rs = source / "src/main.rs"
            main_rs.write_text(main_rs.read_text().replace("Runs inside a phux pane.", "Runs (revision two) inside a phux pane."))
            updated = managed(proof, "update", "com.phux.nvim")
            # Lock is the authoritative active immutable root, not a guessed path.
            lock = Path(work) / "data/phux/plugins/plugins.lock"
            entry = tomllib.loads(lock.read_text())["plugin"][0]
            new = lock.parent / entry["directory"]
            assert new != old, (new, old, updated)
            new_bin = regular_package(new)
            new_hash = digest(new_bin)
            assert new_hash != old_hash, "revision-two binary did not change"
            assert digest(old_bin) == old_hash, "running revision mutated"
            assert (state / "sentinel").read_text() == "persistent-user-state"
            assert (new / "build-state").read_text() == str(state)
            proof.key(client, b"Oold-still-edits\x1b")
            proof.wait(lambda: "old-still-edits" in proof.phux("snapshot", pane), "running old code survives managed update")
            # Force exact reconstruction rather than merely relinking a retained
            # directory. Only the new, never-launched test revision is removed.
            make_writable(new)
            shutil.rmtree(new)
            managed(proof, "restore", "com.phux.nvim")
            assert digest(regular_package(new)) == new_hash
            assert digest(old_bin) == old_hash
            assert (state / "sentinel").read_text() == "persistent-user-state"
            proof.key(client, b"Oold-after-restore\x1b")
            proof.wait(lambda: "old-after-restore" in proof.phux("snapshot", pane), "old running code survives exact restore")
            proof.key(client, b":vsplit\r")
            proof.wait(lambda: len(proof.live()) == 2, "old daemon spawns old-root helper after update/restore")
            proof.key(client, b":qa!\r")
            proof.wait(lambda: not os.path.exists(proof.nvim), "managed editor exits")
            print("ok   external immutable roots, regular executables, state preservation, running old code, exact restore")
        finally:
            proof.close()
            for root in (Path(work) / "data/phux/plugins/revisions").glob("*/*"):
                make_writable(root)


if __name__ == "__main__":
    main()
