"""Read a real source tree without changing it. Keep all state in a temporary directory."""
import argparse
import json
from pathlib import Path
import tempfile
from time import perf_counter
from manual_smoke import session, idle
from memory_index import usage

parser = argparse.ArgumentParser()
parser.add_argument("--exe", type=Path, required=True)
parser.add_argument("--root", type=Path, required=True)
args = parser.parse_args()
exe, root = args.exe.resolve(strict=True), args.root.resolve(strict=True)
with tempfile.TemporaryDirectory() as temp:
    base = Path(temp)
    with session(exe, base, root) as h:
        h.send("winc/pageOpened", dict(page="explore", width=336))
        h.authorize()
        h.take("winc/render", lambda _: "建立工程索引" in h.screen)
        previous = None
        for key in ["reindex","sync-index","sync-index"]:
            t = perf_counter()
            h.click(key)
            h.take("winc/render", lambda _: "停止索引" in h.screen)
            h.take("winc/render", lambda _: "工程索引完成" in h.screen and "停止索引" not in h.screen,timeout=180)
            elapsed = perf_counter() - t
            file = root.parent / f"{root.name}.codescope" / "index.json"
            data = json.loads(file.read_bytes())
            data["files"].sort()
            print(key, f"{elapsed:.3f}s", len(data["files"]), "files",
                  sum(len(x) for _, x in data["files"]), "functions", data["skipped"], "skipped",
                  file.stat().st_size, "bytes", flush=True)
            usage(h,key)
            if previous is not None:
                assert previous == data
                assert "复用 " + str(len(data["files"])) in h.screen
                assert stat.st_mtime_ns == file.stat().st_mtime_ns
                assert stat.st_ino == file.stat().st_ino
            stat = file.stat()
            previous = data
        print("Source lines", sum(len((root / path).read_bytes().splitlines()) for path,_ in data["files"]))
        idle(h)
    with session(exe,base,root) as h:
        t=perf_counter()
        h.send("winc/pageOpened",dict(page="explore",width=336))
        h.authorize()
        h.take("winc/render",lambda _: "已读取本地索引" in h.screen,timeout=30)
        print(f"restore {perf_counter()-t:.3f}s")
        usage(h,"restart")
