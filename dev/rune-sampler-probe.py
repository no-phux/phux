"""Temporary owned-branch MacCloud probe; results are NOT qualification."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "clients/rune/ios"))
from qualify_host import server_environment


def stop(child):
    if child.poll() is None:
        child.terminate()
    try:
        child.wait(timeout=10)
    except subprocess.TimeoutExpired:
        child.kill()
        child.wait(timeout=10)


def await_socket(target, socket):
    deadline = time.monotonic() + 30
    while not socket.is_socket():
        if target.poll() is not None or time.monotonic() >= deadline:
            raise ValueError("owned probe server did not listen")
        time.sleep(0.1)


def capture(target, out, duration, may_die):
    report = out / "sample.txt"
    argv = ["/usr/bin/sample", str(target.pid), str(duration), "100"]
    if may_die:
        argv.append("-mayDie")
    argv.extend(["-file", str(report)])
    started = time.monotonic()
    with (out / "sample.log").open("w") as log:
        recorder = subprocess.Popen(argv, stdout=log, stderr=subprocess.STDOUT)
    receipt = {"target_pid": target.pid, "recorder_pid": recorder.pid, "argv": argv,
               "wall_limit_seconds": duration + 30, "outcome": "pending"}
    try:
        (out / "receipt.json").write_text(json.dumps(receipt, indent=2) + "\n")
        receipt["exit"] = recorder.wait(timeout=duration + 30)
        text = report.read_text() if report.is_file() else ""
        receipt["thread_samples"] = bool(re.search(r"(?m)^\s+[1-9][0-9]* Thread_", text))
        receipt["exact_pid"] = f"(pid {target.pid})" in text
        receipt["outcome"] = "finished"  # Not an assertion that useful stacks exist.
    except subprocess.TimeoutExpired:
        receipt["outcome"] = "timeout"
    finally:
        stop(recorder)
        receipt.update(elapsed_seconds=time.monotonic() - started,
                       recorder_exit=recorder.returncode, target_alive=target.poll() is None)
        (out / "receipt.json").write_text(json.dumps(receipt, indent=2) + "\n")
    return receipt


def run_case(root, label, program, duration, may_die, phux=False):
    out = root / label
    out.mkdir()
    with tempfile.TemporaryDirectory(prefix="rune-sample-", dir="/tmp") as temporary:
        scratch = Path(temporary)
        socket = scratch / "s"
        argv = [str(program)]
        if phux:
            argv.extend(["--socket", str(socket), "server", "--session", "sample-control"])
        with (out / "target.log").open("w") as log:
            target = subprocess.Popen(argv, env=server_environment(scratch),
                                      stdout=log, stderr=subprocess.STDOUT)
        try:
            (out / "target-pid.txt").write_text(str(target.pid) + "\n")
            if phux:
                await_socket(target, socket)
            return capture(target, out, duration, may_die)
        finally:
            stop(target)


def recorded_case(root, case):
    label, *arguments = case
    try:
        return run_case(root, label, *arguments)
    except Exception as error:
        # A failed diagnostic control must not hide the remaining controls.
        # Interruptions (BaseException) still abort normally.
        result = {"outcome": "error", "error_type": type(error).__name__, "error": str(error)}
        out = root / label
        out.mkdir(exist_ok=True)
        (out / "failure.json").write_text(json.dumps(result, indent=2) + "\n")
        return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--quick", action="store_true")
    args = parser.parse_args()
    os.umask(0o077)
    binary = args.binary.resolve(strict=True)
    out = args.out.resolve()
    out.mkdir(mode=0o700)
    rust = out / "idle.rs"
    rust.write_text('fn main() { loop { std::thread::sleep(std::time::Duration::from_secs(1)); } }\n')
    fixture = out / "idle"
    subprocess.run(["rustc", str(rust), "-C", "opt-level=1", "-C", "debuginfo=line-tables-only",
                    "-o", str(fixture)], check=True, timeout=60)
    metadata = {"binary_bytes": binary.stat().st_size,
                "binary_sha256": hashlib.file_digest(binary.open("rb"), "sha256").hexdigest(),
                "release_qualification": False, "cases": {}}
    cases = [("rust-maydie", fixture, 1, True, False),
             ("phux-no-maydie", binary, 1 if args.quick else 3, False, True),
             ("phux-maydie", binary, 1 if args.quick else 3, True, True)]
    if not args.quick:
        cases.extend([("phux-maydie-15s", binary, 15, True, True),
                      ("phux-no-maydie-150s", binary, 150, False, True)])
    for case in cases:
        metadata["cases"][case[0]] = recorded_case(out, case)
        (out / "results.json").write_text(json.dumps(metadata, indent=2) + "\n")
    print(json.dumps(metadata, indent=2))


if __name__ == "__main__":
    main()
