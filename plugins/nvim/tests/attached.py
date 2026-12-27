#!/usr/bin/env python3
"""Two real TUI PTYs, distinct buffers, native navigation/resize and a clean
Neovim. Requires pyte==0.8.2. All RPC inspection uses a TEST-ONLY Neovim socket;
editing and navigation go through the actual attached clients, never send-keys.
Usage: attached.py [phux [phux2.sock]]; the socket's name asks for a 2.0 server.
PHUX_NVIM_BIN overrides the package executable.
"""
import codecs
import fcntl
import json
import os
import pty
import re
import select
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import termios
import time
from pathlib import Path

import pyte

HERE = Path(__file__).resolve().parent.parent
BIN = Path(os.environ.get("PHUX_NVIM_BIN", HERE / "bin/phux-nvim")).resolve()
PHUX = str(Path(sys.argv[1] if len(sys.argv) > 1 else shutil.which("phux")).resolve())
SOCKET = sys.argv[2] if len(sys.argv) > 2 else "s"


class Client:
    def __init__(self, env, rows, cols):
        self.rows, self.cols = rows, cols
        self.pid, self.tty = pty.fork()
        if self.pid == 0:
            os.execve(PHUX, [PHUX, "attach", "nvim-test"], env)
        fcntl.ioctl(self.tty, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))
        self.screen = pyte.Screen(cols, rows)
        self.stream = pyte.Stream(self.screen)
        self.decode = codecs.getincrementaldecoder("utf-8")("replace")

    def read(self):
        try:
            data = os.read(self.tty, 65536)
        except OSError:
            return
        if b"\x1b[c" in data:
            os.write(self.tty, b"\x1b[?62;22c")
        self.stream.feed(self.decode.decode(data))

    def write(self, data):
        os.write(self.tty, data)

    def divider(self):
        # The real per-client vertical border, not a headless recomposition.
        line = self.screen.display[self.rows // 2]
        positions = [i for i, c in enumerate(line) if c in "│┃"]
        return positions[-1] if positions else None

    def close(self):
        os.close(self.tty)
        try:
            os.kill(self.pid, signal.SIGTERM)  # ONLY our recorded pty child
        except ProcessLookupError:
            pass
        os.waitpid(self.pid, 0)


class Proof:
    def __init__(self, work):
        self.work = Path(work)
        self.clients = []
        # A phux built from source holds no terminal client, so whoever runs this may name one.
        self.env = {k: v for k, v in os.environ.items()
                    if k == "PHUX_BLOOD_TUI" or not k.startswith(("PHUX_", "TMUX"))}
        self.sock = str(self.work / SOCKET)
        self.nvim = str(self.work / "n")
        self.env.update(PHUX_SOCKET=self.sock, XDG_RUNTIME_DIR=work,
                        XDG_CONFIG_HOME=str(self.work / "config"),
                        XDG_DATA_HOME=str(self.work / "data"),
                        XDG_STATE_HOME=str(self.work / "state"), TERM="xterm-256color",
                        SHELL="/bin/sh", ENV="/dev/null", TMPDIR="/tmp",
                        # A released phux newer than this build puts up an
                        # update toast that takes the first key typed.
                        PHUX_NO_UPDATE_CHECK="1")
        shim = self.work / "shim"
        shim.mkdir()
        (shim / "phux").symlink_to(PHUX)
        self.env["PATH"] = str(shim) + ":" + self.env["PATH"]
        self.server = subprocess.Popen(
            [PHUX, "server", "--socket", self.sock, "--session", "nvim-test"],
            env=self.env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        print("recorded server PID", self.server.pid)

    def pump(self, seconds=.15):
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            readers = [c.tty for c in self.clients]
            ready, _, _ = select.select(readers, [], [], .02)
            for client in self.clients:
                if client.tty in ready:
                    client.read()

    def wait(self, pred, why):
        end = time.monotonic() + 8
        while time.monotonic() < end:
            self.pump(.04)
            if pred():
                print("ok  ", why)
                return
        for i, c in enumerate(self.clients):
            print("CLIENT", i, "\n".join(c.screen.display), file=sys.stderr)
        raise AssertionError(why)

    def phux(self, *args):
        return subprocess.run([PHUX, *args], env=self.env, capture_output=True,
                              text=True, timeout=10, check=True).stdout

    def live(self):
        said = json.loads(self.phux("ls", "--json"))
        # Only a server of 2.0 says `blocks`, so this also shows that it is the one asked for.
        if SOCKET == "phux2.sock":
            return [b["at"] for b in said["blocks"] if b["state"] == "running"]
        return [r["id"] for r in said["resources"] if r["lifecycle"] == "running"]

    def lua(self, expr):
        # nvim's own test listener, not a new plugin RPC or focus bridge.
        encoded = "json_encode(luaeval(" + "'" + expr.replace("'", "''") + "'))"
        result = subprocess.run(["nvim", "--server", self.nvim, "--remote-expr", encoded],
                                env=self.env, capture_output=True, text=True,
                                timeout=10, check=True)
        return json.loads(result.stdout)

    def key(self, client, keys, delay=.2):
        client.write(keys)
        self.pump(delay)

    def native(self, client, key):
        self.key(client, b"\x01" + key)

    def buffers(self):
        return self.lua("(function() local r={} for _,b in ipairs(vim.api.nvim_list_bufs()) do "
                        "local n=vim.api.nvim_buf_get_name(b); if n~='' then "
                        "r[vim.fn.fnamemodify(n, ':t')]=vim.api.nvim_buf_get_lines(b,0,-1,false) "
                        "end end return r end)()")

    def contains(self, name, marker):
        return marker in "\n".join(self.buffers().get(name, []))

    def assert_destinations(self, expected):
        buffers = self.buffers()
        for name, markers in expected.items():
            text = "\n".join(buffers[name])
            for marker in markers:
                assert marker in text, (name, marker, buffers)
                for other, lines in buffers.items():
                    if other != name:
                        assert marker not in "\n".join(lines), ("wrong buffer", marker, buffers)
        print("ok   distinct buffers contain only their own identifiable edits")

    def assert_sizes(self, panes):
        wins = self.lua("(function() local r={} for _,w in ipairs(vim.api.nvim_list_wins()) do "
                        "local c=vim.api.nvim_win_get_config(w); if c.external then "
                        "r[#r+1]={name=vim.fn.fnamemodify(vim.api.nvim_buf_get_name(vim.api.nvim_win_get_buf(w)), ':t'), "
                        "width=vim.api.nvim_win_get_width(w), height=vim.api.nvim_win_get_height(w), "
                        "status=vim.api.nvim_get_option_value('statusline',{win=w})} end end return r end)()")
        for pane, name in panes.items():
            frame = json.loads(self.phux("snapshot", pane, "--json"))
            # Compare actual Neovim text-grid + local statusline against the
            # effective terminal screen; it need not be independent per viewer.
            win = next(w for w in wins if w["name"] == name)
            assert win["status"], win
            screen = frame.get("screen", frame)
            cols = screen.get("cols", screen.get("width"))
            rows = screen.get("rows", screen.get("height"))
            assert cols is not None and rows is not None, frame
            print("grid", name, {k: win[k] for k in ["width", "height"]}, "terminal", cols, rows)
            assert win["width"] == cols, (win, frame)
            # Pane helper reserves one command/message row; statusline is in
            # the remaining window rectangle.
            assert win["height"] + 2 == rows, (win, frame)
            assert name in screen["lines"][rows - 2], (name, screen["lines"])
        print("ok   actual Neovim grid and statusline dimensions match terminal sizes")

    def run(self):
        self.wait(lambda: os.path.exists(self.sock), "private server started")
        a = Client(self.env, 40, 160)
        self.clients.append(a)
        print("recorded client A PID", a.pid)
        self.pump(1)
        for name, text in [("a.txt", "alpha"), ("b.txt", "bravo")]:
            (self.work / name).write_text(text + "\n")
        first = self.live()[0]
        # As e2e.sh does: type only once the pane's shell prompts, or the
        # command can reach it before it reads input.
        self.wait(lambda: re.search(r"[#$%>] *$", self.phux("snapshot", first), re.MULTILINE),
                  "the pane's shell is ready")
        self.key(a, b"\r", .4)
        self.key(a, f"cd '{self.work}' && '{BIN}' --clean --cmd 'set splitright splitbelow' --listen '{self.nvim}' a.txt\r".encode())
        self.wait(lambda: "alpha" in self.phux("snapshot", first), "clean Neovim through real client A")
        self.key(a, b":vsplit b.txt\r")
        self.wait(lambda: len(self.live()) == 2, "split becomes a real physical pane")
        second = next(p for p in self.live() if p != first)
        self.wait(lambda: "bravo" in self.phux("snapshot", second), "second pane has a DIFFERENT buffer")
        # WinEnter callback makes target selection deliberately slow. Both PTYs
        # send A/B/A while that selection and input processing are in flight.
        self.lua("vim.api.nvim_create_autocmd('WinEnter',{callback=function() vim.wait(35) end})")
        b = Client(self.env, 32, 124)
        self.clients.append(b)
        print("recorded client B PID", b.pid)
        self.pump(1)
        self.native(a, b"h")
        self.native(b, b"l")
        expected = {"a.txt": [], "b.txt": []}
        # One shared Insert mode, not independent O/Esc sessions: terminal read
        # boundaries may interleave clients, but must never redirect their text.
        self.key(a, b"gg0i")
        for i in range(8):
            ma, mb, mc = f"A{i:02}-left", f"B{i:02}-right", f"C{i:02}-left"
            for client, marker in [(a, ma), (b, mb), (a, mc)]:
                client.write((marker + "\r").encode())
                self.pump(.012)
            expected["a.txt"].extend([ma, mc])
            expected["b.txt"].append(mb)
            self.wait(lambda mc=mc, mb=mb: self.contains("a.txt", mc) and self.contains("b.txt", mb),
                      f"adversarial A/B/A {i}")
        self.key(a, b"\x1b")
        self.assert_destinations(expected)
        # A bracketed paste split inside a multibyte codepoint must survive the
        # terminal, helper parser, serialized RPC and real Neovim paste handler.
        self.key(a, b"O")
        paste_text = "paste-界\U0001f980-left"
        paste = paste_text.encode()
        self.key(a, b"\x1b[200~" + paste[:7], .04)
        self.key(a, paste[7:9], .04)
        self.key(a, paste[9:] + b"\x1b[201~", .08)
        self.key(a, b"\x1b")
        expected["a.txt"].append(paste_text)
        self.wait(lambda: self.contains("a.txt", paste_text), "split UTF-8 paste reaches only its physical pane")
        # Internal editor movement gives no client-focus authority. Native
        # focus-away/return and immediate typing must hit the physical pane.
        self.key(a, b"\x17")
        self.key(a, b"w")
        self.native(a, b"l")
        self.native(a, b"h")
        self.key(a, b"Ophysical-return\x1b")
        self.key(b, b"Opeer-still-right\x1b")
        expected["a.txt"].append("physical-return")
        expected["b.txt"].append("peer-still-right")
        self.wait(lambda: self.contains("b.txt", "peer-still-right"), "native navigation did not steal peer input focus")
        self.assert_destinations(expected)
        self.wait(lambda: a.divider() is not None and b.divider() is not None, "both real client layouts have borders")
        before = (a.divider(), b.divider())
        # The server holds the splits, so a resize in one client is seen in both.
        def moved(was, way):
            now = (a.divider(), b.divider())
            return None not in now and all((n - w) * way > 0 for n, w in zip(now, was))

        self.native(a, b"L")
        self.wait(lambda: moved(before, 1),
                  "A's native resize moves the border in both clients")
        after = (a.divider(), b.divider())
        self.native(b, b"H")
        self.wait(lambda: moved(after, -1),
                  "B's native resize moves it back in both clients")
        self.key(a, b"Oresize-A\x1b")
        self.key(b, b"Oresize-B\x1b")
        expected["a.txt"].append("resize-A")
        expected["b.txt"].append("resize-B")
        self.wait(lambda: self.contains("b.txt", "resize-B"), "native resize preserves each client's input destination")
        self.assert_destinations(expected)
        self.pump(.5)
        self.assert_sizes({first: "a.txt", second: "b.txt"})
        # A legitimate focused float remains a subcontext of its physical pane.
        self.lua("(function() local w=vim.api.nvim_get_current_win(); "
                 "local buf=vim.api.nvim_create_buf(false,true); "
                 "vim.api.nvim_buf_set_name(buf,'float-test'); "
                 "vim.api.nvim_open_win(buf,true,{relative='win',win=w,row=1,col=1,width=20,height=3}) end)()")
        self.key(b, b"ifloat-owned\x1b")
        self.wait(lambda: self.contains("float-test", "float-owned"), "typing retains legitimate float subcontext")
        self.lua("vim.api.nvim_win_close(vim.api.nvim_get_current_win(),true)")
        self.key(b, b":qa!\r")
        self.wait(lambda: not os.path.exists(self.nvim), "Neovim exits cleanly")

    def close(self):
        if os.path.exists(self.nvim):
            try:
                self.lua("vim.cmd('qa!')")
            except (subprocess.SubprocessError, json.JSONDecodeError):
                pass
        for client in self.clients:
            client.close()
        self.server.terminate()  # ONLY our recorded server process
        self.server.wait(timeout=10)
        print("all recorded test processes reaped")


def main():
    with tempfile.TemporaryDirectory(prefix="pn-attached-", dir="/tmp") as work:
        proof = Proof(work)
        try:
            proof.run()
        finally:
            proof.close()


if __name__ == "__main__":
    main()
