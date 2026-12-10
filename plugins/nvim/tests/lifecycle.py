#!/usr/bin/env python3
"""Real external managed install/update/exact restore, keeping old Neovim live.
Launches the declared com.phux.nvim/editor pane via native F5 on a real PTY,
using the supplied dev CLI and private config/data/state.
"""
import hashlib
import json
import os
import shutil
import stat
import subprocess
import tempfile
import time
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


def clean_pane_fixture(source, proof):
    """Only the scratch declaration gains private test argv; its real bin stays."""
    manifest = source / "phux-plugin.toml"
    text = manifest.read_text()
    declaration = next(p for p in tomllib.loads(text)["panes"] if p["id"] == "editor")
    assert declaration["command"] == ["bin/phux-nvim"], declaration
    command = 'command = ["bin/phux-nvim"]'
    assert text.count(command) == 1
    argv = ["bin/phux-nvim", "--clean", "--listen", proof.nvim]
    manifest.write_text(text.replace(command, "command = " + json.dumps(argv)))


def assert_launch_identity(proof, root, state):
    observed = proof.lua("{root=vim.env.PHUX_PLUGIN_ROOT,state=vim.env.PHUX_PLUGIN_STATE,"
                         "plugin=vim.env.PHUX_PLUGIN_ID,pane=vim.env.PHUX_PLUGIN_PANE_ID}")
    assert Path(observed["root"]).resolve() == root.resolve(), observed
    assert Path(observed["state"]).resolve() == state.resolve(), observed
    assert observed["plugin"] == "com.phux.nvim" and observed["pane"] == "editor", observed
    print("ok   actual declared-pane launch identity", observed)


def insert(proof, client, pane, text):
    """Type `text` in Insert mode. A just-painted Neovim can still be reading
    its terminal's answers and swallow the first key, so press `i` until
    Insert mode shows; a repeat only types a stray `i` before `text`."""
    end = time.monotonic() + 8
    while "-- INSERT --" not in proof.phux("snapshot", pane):
        assert time.monotonic() < end, "Neovim never entered Insert mode"
        proof.key(client, b"i")
    proof.key(client, text + b"\x1b")


def launch_declared_editor(proof, root, state):
    config = Path(proof.env["XDG_CONFIG_HOME"]) / "phux/config.toml"
    # Match the ordinary palette/native action args: plugin + pane (not the
    # plugin-action's id spelling). This is not a private spawn or Rust call.
    with config.open("a") as output:
        output.write('\n[keybindings.global]\n'
                     '"F5" = { action = "plugin-pane", plugin = "com.phux.nvim", pane = "editor" }\n')
    proof.phux("config", "reload")
    proof.wait(lambda: os.path.exists(proof.sock), "managed private server ready")
    baseline = set(proof.live())
    assert baseline, "native split needs an unrelated seed shell"
    client = Client(proof.env, 36, 140)
    proof.clients.append(client)
    print("recorded managed client PID", client.pid)
    proof.pump(1)
    proof.key(client, b"\x1b[15~")  # F5 through the actual TUI keybinding dispatcher
    print("sent physical F5 -> plugin-pane com.phux.nvim/editor")
    proof.wait(lambda: len(set(proof.live()) - baseline) == 1, "F5 spawns exactly one declared editor pane")
    pane = next(iter(set(proof.live()) - baseline))
    assert baseline <= set(proof.live()), "launch consumed an unrelated seed execution"
    proof.wait(lambda: os.path.exists(proof.nvim), "declared manifest argv starts clean private Neovim")
    proof.wait(lambda: "[No Name]" in proof.phux("snapshot", pane)
               and any("[No Name]" in line for line in client.screen.display),
               "declared Neovim paints the real native TUI")
    assert_launch_identity(proof, root, state)
    return client, pane, baseline


def main():
    with tempfile.TemporaryDirectory(prefix="pn-lifecycle-", dir="/tmp") as work:
        proof = Proof(work)
        try:
            source = Path(work) / "source"
            shutil.copytree(HERE, source, ignore=shutil.ignore_patterns("bin", "target", "__pycache__"))
            clean_pane_fixture(source, proof)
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
            client, pane, baseline = launch_declared_editor(proof, old, state)
            insert(proof, client, pane, b"old-code-live")
            proof.wait(lambda: "old-code-live" in proof.phux("snapshot", pane), "F5 focused the declared editor; old code edits")
            assert all("old-code-live" not in proof.phux("snapshot", seed) for seed in baseline), "input hit seed shell"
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
            assert "old-code-live" in proof.phux("snapshot", pane), "update lost the old editor buffer"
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
            retained = proof.phux("snapshot", pane)
            assert all(marker in retained for marker in ["old-code-live", "old-still-edits", "old-after-restore"]), retained
            assert_launch_identity(proof, old, state)
            proof.key(client, b":vsplit\r")
            proof.wait(lambda: len(proof.live()) == len(baseline) + 2, "old daemon spawns old-root helper after update/restore")
            assert baseline <= set(proof.live()), "split lost unrelated seed shell"
            proof.key(client, b":qa!\r")
            proof.wait(lambda: not os.path.exists(proof.nvim), "managed editor exits")
            proof.wait(lambda: set(proof.live()) == baseline, "declared editor/helpers retire; unrelated seed remains alive")
            print("ok   native declared-pane launch, immutable roots, regular executables, state, running old code, exact restore")
        finally:
            proof.close()
            for root in (Path(work) / "data/phux/plugins/revisions").glob("*/*"):
                make_writable(root)


if __name__ == "__main__":
    main()
