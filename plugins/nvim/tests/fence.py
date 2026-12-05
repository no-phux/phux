#!/usr/bin/env python3
"""Real production-Lua SafeState fences, mapping prefixes and subcontexts.
No synthetic key is ever injected by the fence protocol.
"""
import os
import select
import subprocess
import tempfile
import time
from pathlib import Path

import msgpack


class Rpc:
    def __init__(self):
        self.scratch = tempfile.TemporaryDirectory(prefix="pn-fence-", dir="/tmp")
        root = Path(self.scratch.name)
        env = {k: v for k, v in os.environ.items() if not k.startswith("PHUX_")}
        env.update(HOME=str(root / "home"), XDG_CONFIG_HOME=str(root / "config"),
                   XDG_DATA_HOME=str(root / "data"), XDG_STATE_HOME=str(root / "state"),
                   XDG_CACHE_HOME=str(root / "cache"), XDG_RUNTIME_DIR=str(root / "run"), TMPDIR="/tmp")
        self.child = subprocess.Popen(["nvim", "--clean", "--embed"], env=env,
                                     stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        self.unpack = msgpack.Unpacker(raw=False)
        self.seq = 0
        self.messages = []

    def send(self, method, args):
        self.seq += 1
        self.child.stdin.write(msgpack.packb([0, self.seq, method, args]))
        self.child.stdin.flush()
        return self.seq

    def until(self, pred):
        end = time.monotonic() + 5
        while time.monotonic() < end:
            for i, msg in enumerate(self.messages):
                if pred(msg):
                    return self.messages.pop(i)
            if select.select([self.child.stdout], [], [], .02)[0]:
                self.unpack.feed(os.read(self.child.stdout.fileno(), 65536))
                self.messages.extend(self.unpack)
        raise AssertionError("timed out waiting for Neovim RPC")

    def response(self, request):
        msg = self.until(lambda m: m[0] == 1 and m[1] == request)
        assert msg[2] is None, msg
        return msg[3]

    def call(self, method, args):
        return self.response(self.send(method, args))

    def lua(self, code, args=None):
        return self.call("nvim_exec_lua", [code, args or []])

    def keys(self, text):
        return self.call("nvim_input", [text])

    def arm(self, sequence):
        return self.send("nvim_exec_lua", ["phux_nvim.fence(...)", [sequence]])

    def fenced(self, sequence):
        return self.until(lambda m: m[0] == 2 and m[1] == "phux_nvim_fence" and m[2][0] == sequence)[2]

    def barrier(self, sequence):
        self.response(self.arm(sequence))
        return self.fenced(sequence)

    def close(self):
        self.child.terminate()  # ONLY this recorded embedded child
        try:
            self.child.wait(timeout=2)
        except subprocess.TimeoutExpired:
            self.child.kill()
            self.child.wait()
        self.scratch.cleanup()


def slow_mapping(rpc, channel):
    rpc.lua("local ch=...; vim.g.test_processed=false; "
            "vim.keymap.set('n','Q',function() vim.rpcnotify(ch,'test_started'); "
            "assert(vim.wait(3000,function() return vim.g.test_release==true end)); "
            "vim.api.nvim_set_current_line('processed'); vim.g.test_processed=true end)", [channel])
    rpc.keys("Q")
    rpc.until(lambda m: m[0] == 2 and m[1] == "test_started")
    rpc.response(rpc.arm(1))  # API can run inside vim.wait, not a processing fence
    assert rpc.call("nvim_get_var", ["test_processed"]) is False
    assert not any(m[0] == 2 and m[1] == "phux_nvim_fence" and m[2][0] == 1 for m in rpc.messages)
    rpc.call("nvim_set_var", ["test_release", True])
    rpc.fenced(1)
    assert rpc.call("nvim_get_var", ["test_processed"]) is True
    print("ok   queued input and armed RPC are NOT completion; SafeState follows slow mapping effect")


def mapping_prefixes(rpc):
    for expr in [False, True]:
        rpc.lua("vim.api.nvim_set_current_line(''); vim.o.timeoutlen=1000; "
                "vim.keymap.set('i','jk',... and function() return '<Esc>' end or '<Esc>',{expr=...})",
                [expr, expr])
        rpc.keys("i")
        rpc.barrier(10)
        rpc.keys("j")
        pending = rpc.arm(11)
        time.sleep(.04)
        mode = rpc.call("nvim_get_mode", [])
        assert mode["blocking"] is True, mode
        rpc.keys("k")  # raw owning continuation while deferred arm is blocked
        rpc.response(pending)
        rpc.barrier(12)  # invalidate any prior SafeState generation
        assert rpc.lua("return vim.api.nvim_get_current_line()") == ""
        assert rpc.call("nvim_get_mode", [])["mode"] == "n"
        print("ok   separate i/j/k reads preserve", "expression" if expr else "normal", "mapping")
    rpc.lua("vim.keymap.set('n',' x',function() vim.api.nvim_set_current_line('leader') end)")
    rpc.keys("<Space>")
    pending = rpc.arm(20)
    time.sleep(.04)
    assert rpc.call("nvim_get_mode", [])["blocking"] is True
    rpc.keys("x")
    rpc.response(pending)
    rpc.barrier(21)
    assert rpc.lua("return vim.api.nvim_get_current_line()") == "leader"
    rpc.keys("d")
    pending = rpc.arm(22)
    assert rpc.call("nvim_get_mode", [])["mode"].startswith("no")
    rpc.keys("d")
    rpc.response(pending)
    rpc.barrier(23)
    assert rpc.lua("return vim.api.nvim_get_current_line()") == ""
    rpc.keys("<C-w>")
    pending = rpc.arm(24)
    assert rpc.call("nvim_get_mode", [])["blocking"] is True
    rpc.keys("w")
    rpc.response(pending)
    rpc.barrier(25)
    print("ok   leader, operator-pending and split CTRL-W continuation reach SafeState without injected input")


def global_mapping_commands(rpc, first):
    second = rpc.lua("return vim.api.nvim_open_win(vim.api.nvim_create_buf(true,false),false,"
                     "{external=true,width=30,height=8})")
    rpc.lua("phux_nvim.select(...)", [first])
    rhs = f"<Cmd>lua vim.api.nvim_set_current_win({second})<CR>iMAP<Esc>"
    rpc.lua("vim.keymap.set('n','Y',...)", [rhs])
    rpc.keys("Y")
    rpc.barrier(26)
    assert rpc.lua("return vim.api.nvim_get_current_line()") == "MAP"
    # The NEXT physical delivery still selects its captured pane, never the
    # mapping's global current window; generated mapping RHS is not client focus.
    rpc.lua("phux_nvim.select(...)", [first])
    rpc.keys("iPHYSICAL<Esc>")
    rpc.barrier(27)
    assert rpc.lua("return vim.api.nvim_get_current_line()") == "PHYSICAL"
    rpc.lua("vim.api.nvim_win_close(...,true)", [second])
    print("ok   mapping-generated global editor commands survive; next physical delivery keeps its own target")


def floats_and_close(rpc, first):
    for relative in ["win", "cursor", "editor"]:
        rpc.lua("phux_nvim.select(...)", [first])
        window = rpc.lua("local relative=...; local c={relative=relative,row=1,col=1,width=10,height=2}; "
                         "if relative=='win' then c.win=vim.api.nvim_get_current_win() end; "
                         "return vim.api.nvim_open_win(vim.api.nvim_create_buf(false,true),true,c)", [relative])
        rpc.lua("phux_nvim.select(...)", [first])
        assert rpc.lua("return vim.api.nvim_get_current_win()") == window
        rpc.keys("iF<Esc>")
        rpc.barrier(30)
        assert rpc.lua("return vim.api.nvim_get_current_line()") == "F"
        rpc.lua("vim.api.nvim_win_close(...,true)", [window])
    print("ok   window/cursor/editor-relative float subcontexts retain physical ownership")
    second = rpc.lua("local w=vim.api.nvim_open_win(vim.api.nvim_create_buf(true,false),false, "
                     "{external=true,width=30,height=8}); phux_nvim.select(...); "
                     "local old=vim.api.nvim_get_current_win(); "
                     "vim.keymap.set('n','X',function() vim.api.nvim_win_close(old,true) end); return w", [first])
    rpc.keys("XiMUST-NOT-FALL-THROUGH<Esc>")
    refused = rpc.barrier(40)
    assert refused[2] is False, refused
    lines = rpc.lua("return vim.api.nvim_buf_get_lines(vim.api.nvim_win_get_buf(...),0,-1,false)", [second])
    assert lines == [""], lines
    failed = rpc.send("nvim_exec_lua", ["phux_nvim.select(...)", [first]])
    response = rpc.until(lambda m: m[0] == 1 and m[1] == failed)
    assert response[2] is not None
    print("ok   closed-target queued tail and failed selection cannot fall through")


def mapped_tail_after_close():
    rpc = Rpc()
    print("recorded mapped-tail Neovim PID", rpc.child.pid)
    try:
        rpc.call("nvim_ui_attach", [80, 24, {"ext_multigrid": True, "ext_linegrid": True}])
        channel = rpc.call("nvim_get_api_info", [])[0]
        source = (Path(__file__).resolve().parent.parent / "src/windows.lua").read_text()
        first = rpc.lua(source, [channel, 80, 23])[0]
        second = rpc.lua("return vim.api.nvim_open_win(vim.api.nvim_create_buf(true,false),false,"
                         "{external=true,width=30,height=8})")
        buffers = rpc.lua("local a,b=...; return {vim.api.nvim_win_get_buf(a),vim.api.nvim_win_get_buf(b)}",
                          [first, second])
        assert buffers[0] != buffers[1], buffers
        rpc.lua("phux_nvim.select(...); local target=...; "
                "vim.keymap.set('n','X',function() vim.api.nvim_win_close(target,true) end); "
                "vim.keymap.set('n','Z','iMAPPED-TAIL<Esc>')", [first])
        rpc.keys("XZ")  # ONE physical read captured for A, not a deliberate global RHS command
        refused = rpc.barrier(140)
        all_buffers = rpc.lua("local r={} for _,b in ipairs(vim.api.nvim_list_bufs()) do "
                              "r[#r+1]={buf=b,lines=vim.api.nvim_buf_get_lines(b,0,-1,false)} "
                              "end return r")
        print("mapped-tail fence", refused, "ALL buffers", all_buffers)
        assert refused[2] is False, (refused, all_buffers)
        # The fallback can be the HIDDEN anchor, not the visible peer. Inspect
        # every buffer, including the closed source's buffer and hidden anchor.
        assert all(line == "" for buf in all_buffers for line in buf["lines"]), all_buffers
        print("ok   closed target refuses the entire queued mapped RHS; ALL buffers remain empty")
    finally:
        rpc.close()


def main():
    rpc = Rpc()
    print("recorded fence Neovim PID", rpc.child.pid)
    try:
        rpc.call("nvim_ui_attach", [80, 24, {"ext_multigrid": True, "ext_linegrid": True}])
        channel = rpc.call("nvim_get_api_info", [])[0]
        source = (Path(__file__).resolve().parent.parent / "src/windows.lua").read_text()
        first = rpc.lua(source, [channel, 80, 23])[0]
        rpc.lua("phux_nvim.select(...)", [first])
        slow_mapping(rpc, channel)
        mapping_prefixes(rpc)
        global_mapping_commands(rpc, first)
        floats_and_close(rpc, first)
    finally:
        rpc.close()
    mapped_tail_after_close()


if __name__ == "__main__":
    main()
