"""Opt-in, bounded native stacks of only the qualification's owned server.

This is stack sampling, not memory/packet capture or a scheduler diagnosis.
No sampling result changes an application deadline or retries enrollment.
"""
import datetime
import json
import os
import re
import subprocess
import time


def start(server, out):
    if os.environ.get("RUNE_QUALIFICATION_SAMPLE_SERVER") != "1":
        return None
    if server is None or server.poll() is not None:
        raise ValueError("server sampling requires the live owned server")
    return ServerSample(server.pid, out)


class ServerSample:
    def __init__(self, pid, out):
        self.out = out
        self.started = time.monotonic()
        self.receipt = {
            "schema": 1, "target_pid": pid, "recorder_pid": None,
            "started_utc": datetime.datetime.now(datetime.timezone.utc).isoformat(),
            "duration_seconds": 150, "interval_ms": 100,
            "recorder_deadline_seconds": 180,
            "exit": None, "retained": False,
        }
        report = out / "server.sample.txt"
        if report.exists():
            raise ValueError("server sample output already exists")
        self.write_receipt()
        with (out / "server-sample.log").open("w") as log:
            self.process = subprocess.Popen(
                ["/usr/bin/sample", str(pid), "150", "100", "-mayDie", "-file", str(report)],
                stdout=log, stderr=subprocess.STDOUT,
            )
        self.receipt["recorder_pid"] = self.process.pid
        try:
            self.write_receipt()
        except OSError:
            # Construction has not handed ownership to the lane yet.
            self.process.kill()
            self.process.wait(timeout=10)
            raise

    def write_receipt(self):
        (self.out / "server-sample.json").write_text(json.dumps(self.receipt, indent=2) + "\n")

    def finish(self):
        # Keep the target alive until the recorder naturally finishes. Early
        # target shutdown can leave symbols but no actual samples on CI.
        # Initialization/finalization share one 180s bound from spawn, not a
        # fresh budget at cleanup. A hung recorder owns only its Popen PID.
        remaining = max(0.0, self.started + 180 - time.monotonic())
        try:
            code = self.process.wait(timeout=remaining)
        except subprocess.TimeoutExpired:
            self.process.kill()
            code = self.process.wait(timeout=10)
        report = self.out / "server.sample.txt"
        self.receipt.update(
            exit=code, elapsed_seconds=time.monotonic() - self.started,
            finished_utc=datetime.datetime.now(datetime.timezone.utc).isoformat(),
            retained=code == 0 and has_stacks(report, self.receipt["target_pid"]),
        )
        self.write_receipt()
        if not self.receipt["retained"]:
            raise ValueError("native server sample was not retained; see server-sample.json/log")


def has_stacks(report, pid):
    if not report.is_file():
        return False
    text = report.read_text()
    # -mayDie can return exit 0 and image symbols but no samples when the
    # target exits during symbol loading. That is not a usable stack capture.
    return f"(pid {pid})" in text and re.search(r"(?m)^\s+[1-9][0-9]* Thread_", text) is not None
