#!/usr/bin/env python3
"""Runtime comparison of two phux builds in an isolated server.

usage: python3 -I forge-eval/runtime.py OUT.json NAME=BIN_DIR [NAME=BIN_DIR ...]

Each build gets its own HOME/XDG dirs and socket, so nothing touches the
user's production server. Builds are run interleaved, ROUNDS times, and the
medians are reported.
"""
import json, os, shutil, signal, statistics, subprocess, sys, tempfile, time

ROUNDS = int(os.environ.get("ROUNDS", "3"))
FLOOD_LINES = int(os.environ.get("FLOOD_LINES", "3000000"))


def env_for(root):
    env = {k: v for k, v in os.environ.items() if not k.startswith("PHUX_")}
    for k in ("HOME", "XDG_STATE_HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME",
              "XDG_CACHE_HOME", "XDG_RUNTIME_DIR", "TMPDIR"):
        d = os.path.join(root, k.lower())
        os.makedirs(d, exist_ok=True)
        env[k] = d
    env["PHUX_SOCKET"] = os.path.join(root, "s.sock")
    env["SHELL"] = "/bin/sh"
    return env


def timed(cmd, env, **kw):
    t = time.perf_counter()
    r = subprocess.run(cmd, env=env, capture_output=True, text=True, **kw)
    return time.perf_counter() - t, r


def rss_cpu(pid):
    out = subprocess.run(["ps", "-o", "rss=,time=", "-p", str(pid)],
                         capture_output=True, text=True).stdout.split()
    if len(out) < 2:
        return None, None
    m, s = out[1].split(":")[-2:]
    return int(out[0]), int(m) * 60 + float(s)


def round_for(name, bindir, rnd):
    phux = os.path.join(bindir, "phux")
    # Short root: the UDS path must stay under 104 bytes.
    root = tempfile.mkdtemp(prefix=f"fg{name[:3]}", dir="/tmp")
    env = env_for(root)
    res = {}
    try:
        res["version_s"] = statistics.median(
            timed([phux, "--version"], env)[0] for _ in range(30))
        t0 = time.perf_counter()
        srv = subprocess.Popen([phux, "server"], env=env, stdin=subprocess.DEVNULL,
                               stdout=open(os.path.join(root, "server.log"), "w"),
                               stderr=subprocess.STDOUT, start_new_session=True)
        while not os.path.exists(env["PHUX_SOCKET"]):
            if srv.poll() is not None or time.perf_counter() - t0 > 20:
                raise RuntimeError(f"server did not start: {open(os.path.join(root, 'server.log')).read()[-2000:]}")
            time.sleep(0.005)
        dt, r = timed([phux, "ls", "--json"], env)
        while r.returncode != 0 and time.perf_counter() - t0 < 20:
            dt, r = timed([phux, "ls", "--json"], env)
        res["server_ready_s"] = time.perf_counter() - t0
        res["ls_s"] = statistics.median(timed([phux, "ls", "--json"], env)[0] for _ in range(100))
        marker = "FLOOD" + "_DONE"
        t = time.perf_counter()
        r = subprocess.run([phux, "new", "-s", "flood", "--json", "--",
                            "sh", "-c", f"seq 1 {FLOOD_LINES}; echo {marker}; sleep 600"],
                           env=env, capture_output=True, text=True)
        if r.returncode != 0:
            raise RuntimeError(f"new failed: {r.stderr}")
        w = subprocess.run([phux, "wait", "flood", "--until", marker, "--timeout", "300"],
                           env=env, capture_output=True, text=True)
        res["flood_s"] = time.perf_counter() - t
        res["flood_ok"] = w.returncode == 0
        res["server_rss_kb"], res["server_cpu_s"] = rss_cpu(srv.pid)
    finally:
        try:
            os.killpg(srv.pid, signal.SIGTERM)
            srv.wait(timeout=10)
        except Exception:
            try:
                os.killpg(srv.pid, signal.SIGKILL)
            except Exception:
                pass
        shutil.rmtree(root, ignore_errors=True)
    return res


def main():
    out = sys.argv[1]
    builds = [a.split("=", 1) for a in sys.argv[2:]]
    runs = {n: [] for n, _ in builds}
    for rnd in range(ROUNDS):
        for n, d in builds:
            runs[n].append(round_for(n, d, rnd))
            print(n, rnd, runs[n][-1], flush=True)
    summary = {}
    for n, rs in runs.items():
        summary[n] = {k: (statistics.median([r[k] for r in rs]) if not isinstance(rs[0][k], bool)
                          else all(r[k] for r in rs)) for k in rs[0]}
    json.dump({"rounds": ROUNDS, "flood_lines": FLOOD_LINES, "runs": runs, "median": summary},
              open(out, "w"), indent=2)
    print(json.dumps(summary, indent=2))


if __name__ == "__main__":
    main()
