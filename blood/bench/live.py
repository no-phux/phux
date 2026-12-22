#!/usr/bin/env python3
"""Attach the Blood client to a live phux server and compare its screen with `phux snapshot`.

usage: live.py BPHUX PHUX SOCKET SESSION [CASES]
The two sides use different engines (Blood vt / libghostty) and different code paths.
"""
import json, random, subprocess, sys, time

BPHUX, PHUX, SOCK, SESSION = sys.argv[1:5]
CASES = int(sys.argv[5]) if len(sys.argv) > 5 else 30


def phux(*args):
    return subprocess.run([PHUX, "--socket", SOCK, *args], capture_output=True, text=True, timeout=20)


def blood(size, text=""):
    r = subprocess.run([BPHUX, SOCK, SESSION, size, "150", text], capture_output=True, text=True, timeout=20)
    if r.returncode:
        raise SystemExit(f"bphux failed: {r.stderr}")
    return [l.rstrip() for l in r.stdout.split("\n")]


def both(size):
    """Read phux's snapshot while the Blood client is attached: a detached pane goes back to its old size."""
    p = subprocess.Popen([BPHUX, SOCK, SESSION, size, "2500"], stdout=subprocess.PIPE, text=True)
    for _ in range(12):
        time.sleep(0.15)
        d = json.loads(phux("snapshot", "--json", SESSION).stdout)
        if f"{d['cols']}x{d['rows']}" == size:
            break
    out = p.communicate(timeout=20)[0]
    if f"{d['cols']}x{d['rows']}" != size:
        raise SystemExit(f"pane is {d['cols']}x{d['rows']}, wanted {size}")
    return trim([l.rstrip() for l in out.split("\n")]), trim([l.rstrip() for l in d["lines"]])


def trim(r):
    while r and not r[-1]:
        r = r[:-1]
    return r


SCENES = [
    "ls -la /usr/bin | head -40",
    r"printf '\033[2J\033[H\033[31mred\033[0m \033[1;44mbold on blue\033[0m\n\033[5;20Hmoved'",
    r"printf '\344\275\240\345\245\275\344\270\226\347\225\214 wide \360\237\221\251\342\200\215\360\237\222\273 zwj e\314\201 combining\n'",
    r"printf '\033[5;15r\033[15;1H\n\n\nscrolled\033[r\n'",
    r"printf '\033[?1049h\033[H\033[2Jalternate screen\033[10;10Hhere\n'",
    r"printf '\033[?1049l'; seq 1 300",
    r"printf '\033(0lqqqk\nx   x\nmqqqj\033(B\n'",
    "head -c 3000 /usr/share/dict/words",
    r"i=0; while [ $i -lt 60 ]; do printf '\033[%d;%dH\033[38;5;%dm*' $((i%20+1)) $((i*7%70+1)) $i; i=$((i+1)); done; printf '\033[0m\033[22;1H'",
    "man ls | head -60",
]
rng = random.Random(7)
same = 0
bad = []
for i in range(CASES):
    scene = SCENES[i % len(SCENES)]
    size = rng.choice(["80x24", "120x40", "61x17", "200x50"])
    # The Blood client itself types the command, as real key events.
    blood(size, "clear; " + scene + "\n")
    time.sleep(0.25)
    a, b = both(size)
    if a == b:
        same += 1
    else:
        bad.append((scene, size, [(n, x, y) for n, (x, y) in enumerate(zip(a + [""] * 60, b + [""] * 60)) if x != y][:3]))
print(f"{same}/{CASES} live screens identical")
for s, z, d in bad:
    print(z, s[:60])
    for n, x, y in d:
        print(f"   row {n}\n     blood {x!r}\n     phux  {y!r}")
