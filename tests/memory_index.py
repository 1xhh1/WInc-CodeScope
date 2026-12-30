"""Windows x64 memory regression test using only a generated, disposable project."""
import argparse
import ctypes as ct
from ctypes import wintypes as wt
import json
import os
from pathlib import Path
from statistics import median
import tempfile
import time

from index_smoke import Harness, Peer, ROOT, put, snapshot
from manual_smoke import close, panel


class Memory(ct.Structure):
    # PROCESS_MEMORY_COUNTERS_EX2. PrivateWorkingSetSize requires a recent Windows.
    _fields_ = [("cb", wt.DWORD), ("faults", wt.DWORD)] + [
        (key, ct.c_size_t) for key in (
            "peak_ws", "ws", "peak_paged", "paged", "peak_nonpaged", "nonpaged",
            "pagefile", "peak_pagefile", "commit", "private_ws", "shared_commit"
        )
    ]


def usage(h, label):
    value = Memory()
    value.cb = ct.sizeof(value)
    handle = wt.HANDLE(int(h.plugin.proc._handle))
    if not ct.WinDLL("kernel32", use_last_error=True).K32GetProcessMemoryInfo(
            handle, ct.byref(value), value.cb):
        raise ct.WinError(ct.get_last_error())
    if not value.private_ws:
        raise RuntimeError("Private working set unavailable on this Windows build")
    mib = [n / (1024 ** 2) for n in (value.private_ws, value.ws, value.peak_ws, value.commit)]
    print(f"{label:20s} private={mib[0]:6.2f}  total={mib[1]:6.2f}  "
          f"peak={mib[2]:6.2f}  commit={mib[3]:6.2f} MiB", flush=True)
    return mib


def fixture(root):
    main = put(root, "app/main.c", "int run(void) { return sample(4); }\n")
    put(root, "src/input.c", "int sample(int x) { return x + 1; }\n")
    for i in range(120):
        put(root, f"include/group_{i % 8}/input_{i}.h", "".join(
            f"#define CHANNEL_{i:03d}_REFERENCE_LEVEL_{j:04d} {j}U\n" for j in range(1000)))
    for i in range(600):
        put(root, f"lib/unit_{i % 24}/module_{i}.c", "".join(
            f"int read_{i}_{j}(int x) {{ return sample(x) + sample(x+1); }}\n" for j in range(12)))
    # Exercise the large-file queue with two files over the threshold.
    for i in range(2):
        put(root, f"tables/table_{i}.c", f"static const int values_{i}[] = {{\n"
            + ("  0x12, 0x34, 0x56, 0x78,\n" * 27000) + "};\n")
    return snapshot(1, main, "run")


def exercise(exe, base, root, state, rounds, editor):
    cache = base / "CodeScope" / "indexes"
    highest = 0
    timings = []
    reference = None
    for run in range(2):
        args = [exe, "--editor-colors"] if editor else exe
        peer = Peer(args, ROOT, env=dict(os.environ, LOCALAPPDATA=str(base)))
        try:
            h = Harness(peer)
            h.send("winc/initialize", dict(protocol=1, locale="zh-CN", workspace=dict(path=str(root))))
            time.sleep(.15)
            initial = usage(h, "initial")
            panel(h, state, "建立工程索引" if not run else "已读取本地索引")
            if not run:
                h.rebuild()
                h.see({"run", "sample"})
                file, = cache.glob("*.json")
                reference = json.loads(file.read_bytes())
                reference["files"].sort()
                assert len(reference["files"]) == 724 and not reference["skipped"]
                assert sum(map(len, reference["macros"].values())) == 120000
            else:
                loaded = usage(h, "from cache")
                for i in range(rounds):
                    start = time.perf_counter()
                    h.rebuild()
                    h.see({"run", "sample"})
                    timings.append(time.perf_counter() - start)
                    result = usage(h, f"rebuild {i+1}")
                    highest = max(highest, result[0])
                    saved = json.loads(file.read_bytes())
                    saved["files"].sort()
                    assert saved == reference, "catalog changed"
                assert not list(cache.glob("*.tmp"))
                close(h)
                time.sleep(.25)
                closed = usage(h, "panel closed")
                h.send("winc/workspaceChanged", {"path": str(base / "unused")})
                time.sleep(.5)
                released = usage(h, "workspace changed")
                assert released[0] < closed[0]
                h.send("winc/workspaceChanged", {"path": str(root)})
                panel(h, state, "已读取本地索引")
                final = usage(h, "reloaded")
            h.send("winc/exit")
            assert peer.proc.wait(5) == 0
        finally:
            peer.close()
    print(f"Median {median(timings):.3f} s. All snapshots identical.")
    return initial[0], max(loaded[0], final[0]), highest, final[2]


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", required=True, type=Path)
    parser.add_argument("--rounds", type=int, default=10)
    parser.add_argument("--editor", action="store_true")
    parser.add_argument("--check", action="store_true", help="Enforce 2/35/50/120 MiB budgets")
    args = parser.parse_args()
    if args.rounds <= 0:
        parser.error("rounds must be positive")
    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp).resolve()
        root = base / "project"
        stats = exercise(args.exe.resolve(strict=True), base, root, fixture(root), args.rounds, args.editor)
        if args.check:
            assert all(measured <= limit for measured, limit in zip(stats, (2, 35, 50, 120))), stats
