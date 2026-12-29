"""Declaration and definition round trips in disposable workspaces."""
import argparse
import json
from pathlib import Path
import tempfile

from index_smoke import put, snapshot
from macro_smoke import host, start
from compat_smoke import capture, check
from manual_smoke import close, quiet


def jump(h, state, path, line, col, *, cold=False):
    pipe = capture(h.user)
    h.action(state, full=cold)
    check(pipe, path, line, col)


def run(exe, base):
    root = base / "project"
    name = "ReadTemp"
    caller = put(root, "run.c", "void Run(void){ ReadTemp(); }")
    source = put(root, "driver/temp.c", '#include "TempAPI.h"\nFUNC(int,CODE) ReadTemp(void){return 2;}')
    header = put(root, "include/TempAPI.h", "/*sensor*/\nextern int\n  ReadTemp(void);")
    site, proto = (source, 2, 16), (header, 3, 3)

    def point(doc, where):
        path, line, col = where
        text = path.read_text(encoding="utf-8-sig")
        assert text.splitlines()[line - 1][col-1:].startswith(name)
        state = snapshot(doc, path, name)
        pos = dict(line=line, column=col)
        state["selections"] = [dict(start=pos, end=pos)]
        return state

    definition = point(1, site)
    declaration = point(2, proto)
    call = snapshot(3, caller, name)
    with host(base, root, exe, locale="zh-CN") as h:
        start(h, definition, "建立工程索引")
        h.rebuild()
        h.take("winc/render", lambda _: "工程索引完成" in h.screen, timeout=240)
        close(h)
        jump(h, definition, *proto)
        jump(h, declaration, *site, cold=True)
        jump(h, call, *site, cold=True)
        quiet(h)
    cache, = (base / "CodeScope/indexes").glob("*.json")
    saved = cache.read_bytes()
    table = json.loads(saved)
    assert table["format"] == 3
    assert sum(len(rows) for rows in table["declarations"].values()) > 0
    with host(base, root, exe) as h:
        start(h, definition, "Index loaded")
        close(h)
        jump(h, definition, *proto)
        jump(h, declaration, *site, cold=True)
        quiet(h)
    assert cache.read_bytes() == saved
    print("PASS: call -> definition, definition <-> declaration, same after restart",
          name, source.name, site[1:], header.name, proto[1:], flush=True)
    with host(base, root, exe) as h:
        start(h, definition, "Index loaded")
        other = put(root, "other/api.h", "int ReadTemp(void);\n")
        h.click("reindex")
        h.take("winc/render", lambda _: "Index ready" in h.screen)
        close(h)
        h.action(definition)
        pick = h.take("winc/showPick")
        assert pick["params"]["title"] == "Choose a declaration"
        items = pick["params"]["items"]
        assert len(items) == 2
        i = next(i for i, item in enumerate(items) if "other" in item["detail"])
        pipe = capture(h.user)
        h.send(id=pick["id"], result={"index": i})
        check(pipe, other, 1, 5)
        h.action(definition)
        h.send(id=h.take("winc/showPick")["id"], result=None)
        quiet(h)
    del table["declarations"]
    for version in (1, 2):
        table["format"] = version
        if version == 1:
            table.pop("macros", None)
        cache.write_text(json.dumps(table), encoding="utf8")
        stamp = cache.stat().st_mtime_ns
        with host(base, root, exe) as h:
            start(h, definition, "Index loaded")
            assert "Rebuild once" in h.screen
            close(h)
            h.action(definition)
            assert "Rebuild" in h.take("winc/notify")["params"]["message"]
            jump(h, declaration, *site, cold=True)
            quiet(h)
        assert cache.stat().st_mtime_ns == stamp
    print("PASS: ambiguity, cancellation, both legacy indexes, no implicit rebuild")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path, required=True)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        run(args.exe.resolve(strict=True), Path(tmp).resolve())
