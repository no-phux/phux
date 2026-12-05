#!/usr/bin/env python3
"""Exercise the production Lua processing fence against real clean Neovim.
An nvim_input acknowledgement must precede a deliberately slow mapping's side
effect, while the <Ignore> consumption notification must follow that effect.
"""
import os
import select
import subprocess
import time
from pathlib import Path

import msgpack


class Rpc:
    def __init__(self):
        self.child = subprocess.Popen(["nvim", "--clean", "--embed"],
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

    def close(self):
        self.child.terminate()  # only this recorded embedded Neovim
        self.child.wait(timeout=5)


def main():
    rpc = Rpc()
    print("recorded fence Neovim PID", rpc.child.pid)
    try:
        rpc.call("nvim_ui_attach", [80, 24, {"ext_multigrid": True, "ext_linegrid": True}])
        channel = rpc.call("nvim_get_api_info", [])[0]
        source = (Path(__file__).resolve().parent.parent / "src/windows.lua").read_text()
        first = rpc.lua(source, [channel, 80, 23])[0]
        # The production callback is registered first; an additional test-only
        # callback observes the buffer AT consumption, not via a later eval.
        rpc.lua("local ch=...; vim.g.test_processed=false; "
                "vim.keymap.set('n','Q',function() "
                "assert(vim.wait(3000,function() return vim.g.test_release==true end)); "
                "vim.api.nvim_set_current_line('processed'); vim.g.test_processed=true end); "
                "vim.on_key(function(k) if k==vim.api.nvim_replace_termcodes('<Ignore>',true,false,true) then "
                "vim.rpcnotify(ch, 'test_observed', vim.api.nvim_get_current_line()) end end)", [channel])
        started = time.monotonic()
        assert rpc.call("nvim_input", ["Q"]) == 1
        queued_at = time.monotonic() - started
        assert rpc.call("nvim_get_var", ["test_processed"]) is False
        assert rpc.call("nvim_input", ["<Ignore>"]) == 8
        # Release through the ordinary RPC event loop only AFTER proving that
        # input and marker acknowledgements did not mean execution completed.
        rpc.call("nvim_set_var", ["test_release", True])
        fence = rpc.until(lambda m: m[0] == 2 and m[1] == "phux_nvim_fence")
        assert fence[2] == [first, True], fence
        observed = rpc.until(lambda m: m[0] == 2 and m[1] == "test_observed")
        assert observed[2] == ["processed"], observed
        elapsed = time.monotonic() - started
        assert rpc.call("nvim_get_var", ["test_processed"]) is True
        print(f"ok   input queued at {queued_at:.3f}s; processing fence at {elapsed:.3f}s AFTER explicit mapping release/effect")
        # Marker must be harmless in insert, command-line and operator-pending
        # contexts, and acknowledge a partial CTRL-W without scheduled deadlock.
        for keys, mode in [("iabc", "i"), ("<Esc>:let g:x=1", "c"),
                           ("<CR>d", "no"), ("<Esc><C-w>", "n"), ("w", "n")]:
            rpc.call("nvim_input", [keys])
            rpc.call("nvim_input", ["<Ignore>"])
            rpc.until(lambda m: m[0] == 2 and m[1] == "phux_nvim_fence")
            actual = rpc.call("nvim_get_mode", [])
            assert actual["mode"] == mode, (keys, actual)
        print("ok   fence preserves insert/command/operator state and does not deadlock partial CTRL-W")
        second = rpc.lua("local w=vim.api.nvim_open_win(vim.api.nvim_create_buf(true,false),false, "
                         "{external=true,width=30,height=8}); phux_nvim.select(...); "
                         "local old=vim.api.nvim_get_current_win(); "
                         "vim.keymap.set('n','X',function() vim.api.nvim_win_close(old,true) end); return w", [first])
        rpc.call("nvim_input", ["XiMUST-NOT-FALL-THROUGH<Esc>"])
        rpc.call("nvim_input", ["<Ignore>"])
        refused = rpc.until(lambda m: m[0] == 2 and m[1] == "phux_nvim_fence")
        assert refused[2][1] is False, refused
        lines = rpc.lua("return vim.api.nvim_buf_get_lines(vim.api.nvim_win_get_buf(...),0,-1,false)", [second])
        assert lines == [""], lines
        failed = rpc.send("nvim_exec_lua", ["phux_nvim.select(...)", [first]])
        response = rpc.until(lambda m: m[0] == 1 and m[1] == failed)
        assert response[2] is not None, response
        print("ok   close during queued input refuses its tail; failed selection cannot fall through")
    finally:
        rpc.close()


if __name__ == "__main__":
    main()
