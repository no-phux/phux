"""Install the local plugin and exercise mail through Codex without a model call."""

import json
from contextlib import suppress
import os
from pathlib import Path
import selectors
import signal
import subprocess
import sys
import tempfile


class AppServer:
    def __init__(self, child):
        self.child = child
        self.request_id = 0
        self.pending = b""

    def send(self, message):
        self.child.stdin.write(json.dumps(message).encode() + b"\n")
        self.child.stdin.flush()

    def call(self, method, params):
        self.request_id += 1
        self.send({"id": self.request_id, "method": method, "params": params})
        with selectors.DefaultSelector() as selector:
            selector.register(self.child.stdout, selectors.EVENT_READ)
            while True:
                if b"\n" not in self.pending:
                    if not selector.select(timeout=20):
                        raise AssertionError(f"Codex did not answer {method}")
                    chunk = os.read(self.child.stdout.fileno(), 65536)
                    if not chunk:
                        raise AssertionError(f"Codex exited during {method}")
                    self.pending += chunk
                    continue
                line, self.pending = self.pending.split(b"\n", 1)
                reply = json.loads(line)
                if reply.get("id") == self.request_id:
                    assert "error" not in reply, reply
                    return reply["result"]


def smoke(phux, scratch):
    repo = Path(__file__).resolve().parents[3]
    (scratch / "codex").mkdir()
    env = {
        "PATH": f"{phux.parent}{os.pathsep}{os.environ['PATH']}",
        "CODEX_HOME": str(scratch / "codex"),
        "XDG_CONFIG_HOME": str(scratch / "config"),
        "XDG_STATE_HOME": str(scratch / "state"),
        "XDG_RUNTIME_DIR": str(scratch / "run"),
        "PHUX_PROFILE": "codex-smoke",
        "PHUX_AGENT_ADDRESS": "@749",
        "PHUX_WORK_IDLE_EXIT_SECS": "30",
        "OPENAI_BASE_URL": "http://127.0.0.1:1",
        "GIT_ALLOW_PROTOCOL": "file",
    }
    subprocess.run(["codex", "plugin", "marketplace", "add", str(repo)],
                   env=env, cwd=scratch, check=True, timeout=20)
    subprocess.run(["codex", "plugin", "add", "phux@phux"],
                   env=env, cwd=scratch, check=True, timeout=20)
    with subprocess.Popen([phux, "mission", "keeper", "--idle-exit", "30"], env=env,
                          cwd=scratch, stderr=subprocess.DEVNULL) as keeper, subprocess.Popen(
        ["codex", "app-server", "--stdio", "--disable", "remote_plugin"],
        env=env, cwd=scratch, start_new_session=True,
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
    ) as child:
        try:
            rpc = AppServer(child)
            rpc.call("initialize", {"clientInfo": {"name": "phux-smoke", "version": "0.1"}})
            rpc.send({"method": "initialized"})
            skills = rpc.call("skills/list", {"cwds": [str(scratch)]})["data"]
            assert any(skill["name"] == "phux:phux-mail" and skill["enabled"]
                       for entry in skills for skill in entry["skills"])
            thread = rpc.call("thread/start", {"cwd": str(scratch), "ephemeral": True})
            thread_id = thread["thread"]["id"]
            servers = rpc.call("mcpServerStatus/list", {"threadId": thread_id})["data"]
            server = next(entry["name"] for entry in servers if "phux_mail_send" in entry["tools"])

            def mail(tool, arguments):
                reply = rpc.call("mcpServer/tool/call", {
                    "threadId": thread_id, "server": server, "tool": "phux_mail_" + tool,
                    "arguments": arguments,
                })
                assert not reply.get("isError"), reply
                return reply["structuredContent"]

            sent = mail("send", {
                "to": ["@749"], "thread": "codex-smoke", "message": "mail round trip",
                "operation_id": "abc00000000000000000000000000001",
            })["mail"]
            assert sent["from"] == "@749", sent
            cli = subprocess.check_output([phux, "mail", "read", "--peek", "--json"],
                                          env=env, cwd=scratch, timeout=10)
            assert json.loads(cli)["mail"][0]["id"] == sent["id"]
            assert mail("read", {"peek": True})["mail"][0]["id"] == sent["id"]
            first_ack = mail("ack", {"id": sent["id"]})["mail"]["acked_at"]
            assert first_ack
            assert mail("ack", {"id": sent["id"]})["mail"]["acked_at"] == first_ack
            assert mail("read", {"peek": True})["mail"] == []
        finally:
            with suppress(ProcessLookupError):
                os.killpg(child.pid, signal.SIGTERM)
            keeper.terminate()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="px-codex-", dir="/tmp") as directory:
        smoke(Path(sys.argv[1]).absolute(), Path(directory))
    print("Codex plugin install, address routing, peek, and acknowledgement passed")
