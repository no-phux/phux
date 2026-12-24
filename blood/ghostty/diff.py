"""Feeds the same random output to two engines and compares every cell, the cursor and the modes.

usage: diff.py OURS.dylib THEIRS.dylib [CASES] [SEED]
Prints each kind of difference once, with the shortest input that shows it.
"""
import ctypes as c
import random
import sys

V = c.c_void_p


class Coordinate(c.Structure):
    _fields_ = [("x", c.c_uint16), ("y", c.c_uint32)]


class Point(c.Structure):
    _fields_ = [("tag", c.c_int), ("pad", c.c_int), ("x", c.c_uint16), ("y", c.c_uint32), ("rest", c.c_uint64)]


class Ref(c.Structure):
    _fields_ = [("node", V), ("x", c.c_uint16), ("y", c.c_uint16)]


class Style(c.Structure):
    _fields_ = [("fg", c.c_uint8 * 4), ("bg", c.c_uint8 * 4), ("underline", c.c_uint8 * 4), ("flags", c.c_uint16), ("reserved", c.c_uint16)]


class Mode(c.Structure):
    _fields_ = [("mode", c.c_uint16), ("value", c.c_bool)]


class Engine:
    def __init__(self, path):
        self.lib = lib = c.CDLL(path)
        lib.ghostty_terminal_grid_ref.argtypes = [V, Point, V]
        lib.ghostty_terminal_vt_write.argtypes = [V, c.c_char_p, c.c_size_t]
        lib.ghostty_terminal_free.argtypes = [V]
        lib.ghostty_terminal_get.argtypes = [V, c.c_int, V]
        lib.ghostty_grid_ref_cell.argtypes = [V, V]
        lib.ghostty_grid_ref_style.argtypes = [V, V]
        lib.ghostty_grid_ref_graphemes.argtypes = [V, V, c.c_size_t, V]
        lib.ghostty_cell_get.argtypes = [c.c_uint64, c.c_int, V]

    def view(self, cols, rows, chunks):
        """What a host can see after `chunks`: a list of (name, value)."""
        lib, t = self.lib, V()
        lib.ghostty_terminal_new(None, c.byref(t), c.c_uint16(cols), c.c_uint16(rows))
        for chunk in chunks:
            if isinstance(chunk, tuple):
                lib.ghostty_terminal_resize(t, c.c_uint16(chunk[0]), c.c_uint16(chunk[1]), 8, 16)
                cols, rows = chunk
            else:
                lib.ghostty_terminal_vt_write(t, chunk, len(chunk))
        out = []
        for name, data, kind in (("cursor x", 3, c.c_uint16), ("cursor y", 4, c.c_uint16), ("pending wrap", 5, c.c_bool),
                                 ("screen", 6, c.c_int), ("total rows", 14, c.c_size_t)):
            value = kind()
            lib.ghostty_terminal_get(t, data, c.byref(value))
            out.append((name, value.value))
        for mode in (1, 6, 7, 25, 69, 1000, 1006, 2004, 0x8004):
            value = Mode(mode, False)
            lib.ghostty_terminal_get(t, 37, c.byref(value))
            out.append((f"mode {mode & 0x7FFF}", value.value))
        total = dict(out)["total rows"]
        for y in range(total):
            for x in range(cols):
                ref, cell, style = Ref(), c.c_uint64(), Style()
                if lib.ghostty_terminal_grid_ref(t, Point(2, 0, x, y, 0), c.byref(ref)):
                    out.append((f"ref", (x, y, "missing")))
                    continue
                lib.ghostty_grid_ref_cell(c.byref(ref), c.byref(cell))
                lib.ghostty_grid_ref_style(c.byref(ref), c.byref(style))
                points, n = (c.c_uint32 * 16)(), c.c_size_t()
                lib.ghostty_grid_ref_graphemes(c.byref(ref), points, 16, c.byref(n))
                width, guarded = c.c_int(), c.c_bool()
                lib.ghostty_cell_get(cell, 3, c.byref(width))
                lib.ghostty_cell_get(cell, 8, c.byref(guarded))
                text = tuple(points[: n.value])
                out.append(("text", (x, y, text)))
                out.append(("width", (x, y, width.value)))
                out.append(("style", (x, y, bytes(style).hex())))
                out.append(("protected", (x, y, guarded.value)))
        lib.ghostty_terminal_free(t)
        return out


TEXT = ["a", "bc", "hello", "x" * 7, " ", "\u4e2d", "\u00e9", "e\u0301", "\U0001f600", "\u2500", "\U0001f1fa\U0001f1f8", "\t", "\r", "\n", "\r\n", "\b"]


def piece(r):
    n = lambda: r.choice(["", "", "1", "2", "3", "5", "9", "0"])
    pick = r.random()
    if pick < 0.42:
        return r.choice(TEXT)
    if pick < 0.62:
        return "\x1b[" + n() + r.choice("ABCDEFGILMPSTXZ@`abde")
    if pick < 0.70:
        return f"\x1b[{n()};{n()}{r.choice('Hf')}"
    if pick < 0.78:
        return "\x1b[" + r.choice(["", "1", "2", "3", "?", "?1", "?2"]) + r.choice("JK")
    if pick < 0.86:
        return "\x1b[" + r.choice(["0", "1", "3", "4", "7", "4:3", "31", "42", "38;5;9", "48;2;1;2;3", "38:2::9:8:7", "58;5;3", "22", "39;49"]) + "m"
    if pick < 0.90:
        return f"\x1b[{n()};{n()}r"
    if pick < 0.95:
        return "\x1b[" + r.choice(["?7", "?6", "?25", "?1049", "?47", "?1047", "?69", "4", "20", "?2027", "?1000", "?2004"]) + r.choice("hl")
    return r.choice(["\x1b7", "\x1b8", "\x1bD", "\x1bM", "\x1bE", "\x1bH", "\x1b[3g", "\x1b[g", "\x1b#8", "\x1bc", "\x1b[!p", "\x1b[1\"q", "\x1b[0\"q",
                     "\x1bV", "\x1bW", "\x1b[2\"q", "\x1bN", "\x1bO", "\x1b*0", "\x1b+0", "\x1b[2;5s", "\x1b(0", "\x1b(B", "\x0e", "\x0f", "\x1b[2b", "\x1b[1'}", "\x1b[1'~", "\x1b[2 @", "\x1b[1 A"])


def difference(ours, theirs, cols, rows, chunks):
    a, b = ours.view(cols, rows, chunks), theirs.view(cols, rows, chunks)
    if a == b:
        return None
    for left, right in zip(a, b):
        if left != right:
            return left[0], left[1], right[1]
    return "length", len(a), len(b)


def shorten(ours, theirs, cols, rows, chunks, kind):
    size = max(len(chunks) // 2, 1)
    while True:
        at = 0
        while at < len(chunks):
            fewer = chunks[:at] + chunks[at + size:]
            found = difference(ours, theirs, cols, rows, fewer)
            if found and found[0] == kind:
                chunks = fewer
            else:
                at += size
        if size == 1:
            return chunks
        size //= 2


def main():
    ours, theirs = Engine(sys.argv[1]), Engine(sys.argv[2])
    cases = int(sys.argv[3]) if len(sys.argv) > 3 else 1000
    seed = int(sys.argv[4]) if len(sys.argv) > 4 else 0
    resizes = "resize" in sys.argv
    seen, bad = {}, 0
    for case in range(cases):
        r = random.Random(seed * 1_000_003 + case)
        cols, rows = r.randint(4, 12), r.randint(2, 5)
        chunks = [piece(r).encode() for _ in range(r.randint(3, 25))]
        if resizes:
            chunks.insert(r.randint(1, len(chunks)), (r.randint(3, 14), r.randint(1, 6)))
        found = difference(ours, theirs, cols, rows, chunks)
        if not found:
            continue
        bad += 1
        if len(seen) >= 400:
            continue
        chunks = shorten(ours, theirs, cols, rows, chunks, found[0])
        found = difference(ours, theirs, cols, rows, chunks)
        key = (found[0], tuple(sorted({repr(k)[-3:-1] if isinstance(k, bytes) and k.startswith(b"\x1b") else "text" for k in chunks})))
        old = seen.get(key)
        seen[key] = (old[0] + 1 if old else 1, *(old[1:] if old else (cols, rows, chunks, found)))
    print(f"{cases - bad} of {cases} cases match")
    for key, (count, cols, rows, chunks, found) in sorted(seen.items(), key=lambda kv: -kv[1][0])[:40]:
        shown = chunks if any(isinstance(k, tuple) for k in chunks) else b"".join(chunks)
        print(f"{count:4} {cols}x{rows} {shown!r}: {found[0]} ours {found[1]} theirs {found[2]}")


main()
