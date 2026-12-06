#!/usr/bin/env python3
"""Qualify external examples without touching the installed phux or live server.

Protocol-only is the default. Other modes require an explicit dev binary and a
new artifact directory. A failing/missing adapter is a failure, never a skip.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
TESTS = REPO / "crates/phux/tests/plugins"
sys.path.insert(0, str(TESTS))


def protocol_tests(output):
    env = {key: value for key, value in os.environ.items() if not key.startswith("PHUX_")}
    env["PYTHONDONTWRITEBYTECODE"] = "1"
    suites = [("external-picker", HERE / "external-picker", "test_*.py"),
              ("agent-sidecar", HERE / "agent-sidecar", "test_*.py"),
              ("qualification-fixtures", TESTS, "external_platform_test.py")]
    for package, directory, pattern in suites:
        command = [sys.executable, "-m", "unittest", "discover", "-s", str(directory), "-p", pattern, "-v"]
        result = subprocess.run(command, env=env, capture_output=True, text=True, timeout=90)
        text = result.stdout + result.stderr
        print(text, end="")
        if output:
            (output / (package + ".log")).write_text(text)
        if result.returncode:
            raise AssertionError(package + " protocol tests failed")


def binary(path):
    value = Path(path).expanduser().resolve(strict=True)
    if not value.is_file() or not os.access(value, os.X_OK):
        raise ValueError("not an executable binary: " + str(value))
    return value


def execute_stage(mode, phux, rune, output):
    from external_platform_support import Private
    import external_platform_clients as clients
    import external_platform_lifecycle as lifecycle
    # Short isolated sockets are needed on macOS. All source copies and server
    # state live under this root; only evidence escapes it, not running processes.
    with tempfile.TemporaryDirectory(prefix="phux-ext-", dir="/tmp") as temporary:
        private = Private(Path(temporary).resolve(), phux, HERE, output)
        if mode == "basic":
            lifecycle.run(private, basic=True)
        elif mode == "lifecycle":
            lifecycle.run(private)
        elif mode == "tui":
            clients.tui(private)
            clients.headless_refusals(private)
        elif mode == "rune":
            clients.rune(private, rune)
            clients.headless_refusals(private)
        elif mode == "native":
            import external_platform_native
            external_platform_native.run(private, rune)


def arguments():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--mode", choices=("protocol", "basic", "lifecycle", "tui", "rune", "native", "all"), default="protocol")
    parser.add_argument("--phux", help="explicit development phux executable (never inferred from PATH)")
    parser.add_argument("--rune", help="explicit dev Rune executable; native mode needs feature native-qualification")
    parser.add_argument("--output", type=Path, help="new artifact directory outside the source checkout")
    args = parser.parse_args()
    if args.mode != "protocol" and (not args.phux or not args.output):
        parser.error("non-protocol qualification requires --phux and --output")
    if args.mode in ("all", "rune", "native") and not args.rune:
        parser.error("--rune is required; an unavailable client is not a passing gate")
    return args


def artifacts(path):
    if path is None:
        return None
    output = path.resolve()
    if output.is_relative_to(REPO):
        raise ValueError("artifacts must be outside the source checkout")
    output.mkdir(parents=True, exist_ok=False)
    return output


def initial_report(mode, phux):
    report = {"mode": mode, "passed": [], "native_window_qualified": False,
              "note": "Rune --snap/--tree prove rendering, not a native OS window or accessibility bridge."}
    report["source_commit"] = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=REPO, text=True).strip()
    report["source_dirty"] = bool(subprocess.check_output(["git", "status", "--porcelain"], cwd=REPO))
    if phux:
        report["phux"] = str(phux)
        with phux.open("rb") as executable:
            report["phux_sha256"] = hashlib.file_digest(executable, "sha256").hexdigest()
    return report


def run_modes(args, phux, rune, output, report):
    protocol_tests(output)
    report["passed"].append("copied-package protocol tests (simulated host)")
    modes = ["lifecycle", "tui", "rune"] if args.mode == "all" else [args.mode]
    failures = []
    for mode in modes:
        if mode == "protocol":
            continue
        stage = output / mode
        stage.mkdir()
        try:
            execute_stage(mode, phux, rune, stage)
            report["passed"].append(mode)
            if mode == "native":
                report["native_window_qualified"] = True
                report["note"] = "Native Rune event loop/window pixels qualified; OS input/clipboard/AX transport untested."
        except Exception as error:
            failures.append({"stage": mode, "error": str(error)})
    if failures:
        report["stage_failures"] = failures
        raise AssertionError(failures)


def main():
    args = arguments()
    output = artifacts(args.output)
    phux = binary(args.phux) if args.phux else None
    rune = binary(args.rune) if args.rune else None
    report = initial_report(args.mode, phux)
    try:
        run_modes(args, phux, rune, output, report)
    except Exception as error:
        report["failure"] = str(error)
        raise
    finally:
        if output:
            (output / "report.json").write_text(json.dumps(report, indent=2))
    print("Passed: " + ", ".join(report["passed"]))


if __name__ == "__main__":
    main()
