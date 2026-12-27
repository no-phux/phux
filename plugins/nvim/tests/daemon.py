#!/usr/bin/env python3
"""Actual Rust daemon + clean Neovim, two pane wire helpers, fake spawn adapter.
This is a focused delivery/budget regression, NOT live TUI platform acceptance.
No synthetic input is used to fence, and no production server is contacted.
"""
import json
import os
import re
import secrets
import select
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

import msgpack
from fence import Rpc

HERE = Path(__file__).resolve().parent.parent
BIN = Path(os.environ.get("PHUX_NVIM_BIN", HERE / "bin/phux-nvim")).resolve()


class Remote(Rpc):
    def __init__(self, path):
        self.socket = socket.socket(socket.AF_UNIX)
        self.socket.connect(str(path))
        self.unpack = msgpack.Unpacker(raw=False)
        self.seq, self.messages = 0, []

    def send(self, method, args):
        self.seq += 1
        self.socket.sendall(msgpack.packb([0, self.seq, method, args]))
        return self.seq

    def until(self, pred):
        end = time.monotonic() + 5
        while time.monotonic() < end:
            for index, message in enumerate(self.messages):
                if pred(message):
                    return self.messages.pop(index)
            if select.select([self.socket], [], [], .02)[0]:
                data = self.socket.recv(65536)
                assert data, "Neovim closed inspection socket"
                self.unpack.feed(data)
                self.messages.extend(self.unpack)
        raise AssertionError("timed out waiting for test-only Neovim inspection")

    def close(self):
        self.socket.close()


class Helper:
    def __init__(self, path, pane):
        self.socket = socket.socket(socket.AF_UNIX)
        self.socket.connect(str(path))
        self.socket.settimeout(1)
        self.send(b"h", f"{pane} {pane + 1} 80 24".encode())
        self.output = b""
        self.reader = threading.Thread(target=self.drain, daemon=True)
        self.reader.start()

    def drain(self):
        while True:
            try:
                data = self.socket.recv(65536)
                if not data:
                    return
                self.output = (self.output + data)[-65536:]
            except TimeoutError:
                continue
            except OSError:
                return

    def send(self, kind, data):
        self.socket.sendall(kind + struct.pack("<I", len(data)) + data)

    def keys(self, data):
        self.send(b"i", data)

    def close(self):
        try:
            self.socket.shutdown(socket.SHUT_RDWR)
        except OSError:
            pass
        self.socket.close()
        self.reader.join(timeout=2)
        assert not self.reader.is_alive()


class Fixture:
    def __init__(self, work):
        self.work = Path(work)
        self.runtime = Path("/tmp") / ("phux-nvim." + secrets.token_hex(3))
        self.runtime.mkdir(mode=0o700)
        self.socket = self.runtime / "s"
        self.inspect = self.work / "n"
        self.spawned = self.work / "spawned"
        self.helpers = []
        self.remote = None
        self.log = self.work / "daemon.log"
        self.stderr = self.log.open("w")
        shim = self.work / "bin"
        shim.mkdir()
        # Spawn side effects are recorded, not emulated as editing/focus APIs.
        script = shim / "phux"
        script.write_text(f"#!{sys.executable}\nimport json,sys\n"
                          f"path={str(self.spawned)!r}\n"
                          "if sys.argv[1]=='spawn':\n"
                          "    args=sys.argv[sys.argv.index('--')+1:]\n"
                          "    with open(path,'a') as f: f.write(json.dumps(args)+'\\n')\n"
                          "    print(json.dumps({'terminal_id':int(args[-1])+1}))\n")
        script.chmod(0o755)
        env = {k: v for k, v in os.environ.items() if not k.startswith("PHUX_")}
        env.update(PATH=str(shim) + ":" + env["PATH"], TMPDIR="/tmp",
                   HOME=str(self.work / "home"), XDG_CONFIG_HOME=str(self.work / "config"),
                   XDG_DATA_HOME=str(self.work / "data"), XDG_STATE_HOME=str(self.work / "state"),
                   XDG_CACHE_HOME=str(self.work / "cache"), XDG_RUNTIME_DIR=str(self.work / "run"))
        (self.work / "a.txt").write_text("alpha\n")
        (self.work / "b.txt").write_text("bravo\n")
        self.process = subprocess.Popen(
            [BIN, "daemon", self.socket, "--clean", "--listen", self.inspect, "a.txt"],
            env=env, cwd=work, stdout=subprocess.DEVNULL, stderr=self.stderr)
        print("recorded daemon PID", self.process.pid, "scratch", work)

    def wait(self, predicate, why, timeout=5):
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            if predicate():
                return
            assert self.process.poll() is None, (why, self.log.read_text())
            time.sleep(.01)
        raise AssertionError((why, self.log.read_text()))

    def start(self):
        self.wait(self.socket.exists, "private daemon socket")
        self.helpers.append(Helper(self.socket, 0))
        self.wait(self.inspect.exists, "embedded test-only Neovim listener")
        self.remote = Remote(self.inspect)
        self.wait(lambda: b"alpha" in self.helpers[0].output, "production setup rendered first buffer")
        self.nvim_pid = self.remote.lua("return vim.fn.getpid()")
        print("recorded embedded Neovim PID", self.nvim_pid)
        self.helpers[0].keys(b":vsplit b.txt\r")
        # The file is there before its line is.
        self.wait(lambda: self.spawned.exists() and self.spawned.read_text().endswith("\n"), "ordinary pane spawn")
        args = json.loads(self.spawned.read_text().splitlines()[0])
        assert args[1] == "pane", args
        self.helpers.append(Helper(args[2], int(args[3])))
        self.wait(lambda: b"bravo" in self.helpers[1].output, "second physical helper received its buffer")
        self.wait(lambda: len(self.windows()) == 2, "two real external windows")
        self.first, self.second = self.windows()["a.txt"], self.windows()["b.txt"]
        # Let initial helper/grid setup settle, without an artificial key fence.
        time.sleep(.05)

    def windows(self):
        return self.remote.lua("return (function() local r={} for _,w in ipairs(vim.api.nvim_list_wins()) do "
                               "if vim.api.nvim_win_get_config(w).external then "
                               "r[vim.fn.fnamemodify(vim.api.nvim_buf_get_name(vim.api.nvim_win_get_buf(w)),':t')]=w "
                               "end end return r end)()")

    def line(self, window):
        return self.remote.lua("return vim.api.nvim_buf_get_lines(vim.api.nvim_win_get_buf(...),0,-1,false)", [window])

    def reset(self):
        self.remote.lua("for _,w in ipairs({...}) do "
                        "vim.api.nvim_buf_set_lines(vim.api.nvim_win_get_buf(w),0,-1,false,{''}); "
                        "vim.api.nvim_win_set_cursor(w,{1,0}) end", [self.first, self.second])

    def mode(self):
        return self.remote.call("nvim_get_mode", [])

    def close(self):
        for helper in self.helpers:
            helper.close()
        try:
            self.process.wait(timeout=13)
        except subprocess.TimeoutExpired:
            self.process.terminate()  # ONLY our recorded daemon
            try:
                self.process.wait(timeout=2)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()
        if self.remote:
            self.remote.close()
        self.stderr.close()
        # Successful daemon lifetime cleanup must remove its adopted directory.
        assert not self.runtime.exists(), ("private runtime leaked", self.runtime, self.log.read_text())
        print("reaped daemon and owned embedded child; private runtime removed")


def prefix_case(fixture, lhs, suffix, expected_mode, marker):
    fixture.helpers[0].keys(lhs)
    fixture.wait(lambda: fixture.mode()["blocking"] or fixture.mode()["mode"].startswith("no"),
                 "owner has an incomplete mapping/command")
    fixture.helpers[1].keys(b"i" + marker.encode() + b"\x1b")
    time.sleep(.04)
    mode = fixture.mode()
    assert mode["blocking"] or mode["mode"].startswith("no"), "peer resolved/stole owner's pending prefix"
    fixture.helpers[0].keys(suffix)
    fixture.wait(lambda: fixture.line(fixture.second) == [marker], "queued peer runs after owner continuation")
    assert fixture.mode()["mode"] == expected_mode


def mapping_cases(fixture):
    for expression in [False, True]:
        fixture.reset()
        fixture.remote.lua("vim.o.timeoutlen=1000; local expr=...; "
                           "vim.keymap.set('i','jk',expr and function() return '<Esc>' end or '<Esc>',{expr=expr})",
                           [expression])
        fixture.helpers[0].keys(b"i")
        fixture.wait(lambda: fixture.mode()["mode"] == "i", "shared Insert mode")
        time.sleep(.04)
        prefix_case(fixture, b"j", b"k", "n", "PEER-EXPR" if expression else "PEER-JK")
        assert fixture.line(fixture.first) == [""], "mapping was prematurely resolved as literal jk"
        print("ok   actual daemon preserves separate i/j/k reads with queued peer; expression=", expression)
    fixture.reset()
    fixture.remote.lua("vim.keymap.set('n',' x',function() vim.api.nvim_set_current_line('OWNER-LEADER') end)")
    prefix_case(fixture, b" ", b"x", "n", "PEER-LEADER")
    assert fixture.line(fixture.first) == ["OWNER-LEADER"]
    fixture.reset()
    fixture.remote.lua("vim.api.nvim_buf_set_lines(vim.api.nvim_win_get_buf(...),0,-1,false,{'delete me'})", [fixture.first])
    prefix_case(fixture, b"d", b"d", "n", "PEER-OPERATOR")
    assert fixture.line(fixture.first) == [""]
    print("ok   leader and operator prefixes retain owner while another physical pane waits")
    fixture.reset()
    fixture.remote.lua("local w=...; vim.o.completeopt='menu,menuone'; "
                       "vim.api.nvim_buf_set_lines(vim.api.nvim_win_get_buf(w),0,-1,false,{'alphaOne','alphaTwo','alp'}); "
                       "vim.api.nvim_win_set_cursor(w,{3,2})", [fixture.first])
    fixture.helpers[0].keys(b"A\x0e")
    fixture.wait(lambda: fixture.mode()["mode"] == "ic", "real Insert completion menu")
    fixture.helpers[1].keys(b":call setline(1,'PEER-COMPLETION')\r")
    time.sleep(.04)
    fixture.helpers[0].keys(b"\x19\x1b")
    fixture.wait(lambda: fixture.line(fixture.second) == ["PEER-COMPLETION"], "peer waits for owner completion menu")
    assert fixture.line(fixture.first)[-1].startswith("alpha")
    print("ok   completion subcontext accepts owning continuation before queued peer")
    fixture.reset()
    fixture.remote.lua("vim.g.peer_done=0; local paste=vim.paste; vim.paste=function(lines,phase) "
                       "assert(vim.g.peer_done==1,'owner paste overtook queued peer'); return paste(lines,phase) end")
    fixture.helpers[0].keys(b"i")
    fixture.wait(lambda: fixture.mode()["mode"] == "i", "Insert before paste-tail prefix")
    fixture.helpers[0].keys(b"j")
    fixture.wait(lambda: fixture.mode()["blocking"], "paste-tail pending prefix")
    fixture.helpers[1].keys(b":call setline(1,'PEER') | let g:peer_done=1\r")
    time.sleep(.04)
    fixture.helpers[0].keys(b"k\x1b[200~TAIL\x1b[201~")
    fixture.wait(lambda: fixture.line(fixture.first) == ["TAIL"], "owner paste tail retains original queue position")
    assert fixture.line(fixture.second) == ["PEER"]
    print("ok   only prefix key bypasses peer; that frame's paste tail waits behind the peer")


def stalled_mapping(fixture):
    fixture.remote.lua("vim.g.test_started=false; vim.keymap.set('n','Q',function() "
                       "vim.g.test_started=true; vim.wait(30000,function() return false end) end)")
    fixture.helpers[0].keys(b"Q")
    fixture.wait(lambda: fixture.remote.call("nvim_get_var", ["test_started"]), "real stalled mapping started")


def overflow_case(fixture):
    stalled_mapping(fixture)
    sent = 0
    began = time.monotonic()
    try:
        fixture.helpers[1].keys(b"\x1b[200~")
        for _ in range(128):  # attempted 2 MiB paste; never retained unboundedly
            fixture.helpers[1].keys(b"x" * 16384)
            sent += 16384
    except OSError:
        pass  # explicit fail-closed socket shutdown, not a silent lost batch
    fixture.process.wait(timeout=4)
    log = fixture.log.read_text()
    assert log.count("input admission budget exhausted;") == 1, log
    peak = re.search(r"high-water bytes=(\d+) batches=(\d+)", log)
    assert peak, log
    retained_bytes, retained_batches = map(int, peak.groups())
    assert retained_bytes <= 256 * 1024 and retained_batches <= 64, peak.groups()
    assert retained_bytes > 200000, peak.groups()
    assert time.monotonic() - began < 5
    print("ok   stalled mapping + streamed paste explicitly stopped; ingress-to-fence high-water",
          retained_bytes, "bytes", retained_batches, "batches; sent", sent)


def deadline_case(fixture):
    stalled_mapping(fixture)
    began = time.monotonic()
    fixture.process.wait(timeout=13)
    assert "processing progress deadline" in fixture.log.read_text(), fixture.log.read_text()
    assert time.monotonic() - began < 13
    print("ok   unresolved real mapping/fence has a fixed 10s deadline and bounded owned-child shutdown")


def main():
    for name, case in [("mapping", mapping_cases), ("overflow", overflow_case), ("deadline", deadline_case)]:
        with tempfile.TemporaryDirectory(prefix="pn-daemon-", dir="/tmp") as work:
            fixture = Fixture(work)
            try:
                fixture.start()
                case(fixture)
            finally:
                fixture.close()
            assert not list(Path(work).rglob("*.sock")), name


if __name__ == "__main__":
    main()
