"""Manual-index lifecycle against the shipped process. Never write project files outside tmp."""
import argparse
from contextlib import contextmanager
import ctypes as ct
from ctypes import wintypes as wt
from pathlib import Path
import json
import os
import queue
import tempfile
import time

from index_smoke import Harness, Peer, ROOT, at, press, put, snapshot


@contextmanager
def session(exe, base, root):
    peer = Peer(exe, ROOT, env=dict(os.environ, LOCALAPPDATA=str(base)))
    try:
        h = Harness(peer)
        h.send("winc/initialize", dict(protocol=1,locale="zh-CN", workspace=dict(path=str(root))))
        yield h
        h.send("winc/exit")
        assert peer.proc.wait(5) == 0
    finally:
        peer.close()


def quiet(h, seconds=.35):
    try:
        msg = h.plugin.get(seconds)
    except queue.Empty:
        return
    raise AssertionError(("unexpected idle message", str(msg)[:200]))


def counters(h):
    handle = wt.HANDLE(int(h.plugin.proc._handle))
    values = (ct.c_uint64*6)()
    kernel = ct.WinDLL("kernel32", use_last_error=True)
    assert kernel.GetProcessIoCounters(handle, ct.byref(values))
    times = [ct.c_uint64() for _ in range(4)]
    assert kernel.GetProcessTimes(handle, *map(ct.byref, times))
    return values[0], values[1], values[3], values[4], (times[2].value+times[3].value)/10000


def idle(h):
    quiet(h)
    before = counters(h)
    quiet(h, 1.5)
    after = counters(h)
    diffs = [round(b-a, 3) for a,b in zip(before,after)]
    print("Idle sample 1.5s, delta read/write ops, bytes read/written, CPU ms:", diffs, flush=True)
    assert diffs[:4] == [0]*4, diffs


def panel(h, state, label):
    h.send("winc/pageOpened", dict(page="explore", width=400))
    h.authorize()
    h.send("winc/selectionChanged", {k:v for k,v in state.items() if k != "text"})
    assert h.take("winc/watchSelection",lambda m:m["params"]["enabled"] is False)
    req = h.take("winc/getEditor")
    assert req["params"] == {"text":True}
    h.send(id=req["id"], result=state)
    h.take("winc/render", lambda _: h.graph and label in h.screen)
    assert "查语言服务" not in h.screen and "标记光标处" not in h.screen


def close(h):
    h.send("winc/pageClosed", {"tab": 1})
    assert h.take("winc/watchSelection")["params"]["enabled"] is False


def cold_jump(h, state, expected):
    h.send("winc/action", {"action":"definition"})
    h.authorize()
    for full in (False, True):
        req = h.take("winc/getEditor")
        assert req["params"] == {"text":full}
        h.send(id=req["id"],result=state if full else {k:v for k,v in state.items() if k!="text"})
    h.jump(expected)


def tests(exe, base):
    root = base/"project"
    main = put(root,"main.c","int App(){return Leaf();}")
    leaf = put(root,"lib/leaf.c","// NEVER_PERSIST_THIS_COMMENT\nint Leaf(){return 5;}")
    caller = put(root,"caller.c","void Original(){App();}")
    cache = base/"project.codescope"
    state = snapshot(1, main, "App")
    old = {"Original","App","Leaf"}
    with session(exe, base, root) as h:
        quiet(h)
        assert not cache.exists()
        panel(h, state, "建立工程索引")
        quiet(h)
        assert not cache.exists()
        h.click("refresh")
        assert h.take("winc/watchSelection")["params"]["enabled"]
        h.send("winc/selectionChanged",state)
        h.see({"App","Leaf"}, "建立工程索引")
        h.rebuild()
        h.see(old)
        file, = cache.glob("*.json")
        raw = file.read_bytes()
        assert b"NEVER_PERSIST_THIS_COMMENT" not in raw and b"return 5" not in raw
        saved = file.stat().st_mtime_ns
        caller.write_text("void Changed(){App();}",encoding="utf8")
        h.send("winc/filesChanged",dict(rescan=True,files=[str(caller)]))
        h.send("winc/documentSaved",dict(path=str(caller)))
        quiet(h,.6)
        h.click("refresh")
        assert h.take("winc/watchSelection")["params"]["enabled"]
        h.send("winc/selectionChanged",state)
        h.see(old)
        h.click("reindex")
        h.click("stop")
        h.see(old, "已停止")
        h.click("reindex")
        close(h)
        h.send("winc/selectionChanged",state)
        h.send("winc/filesChanged",dict(rescan=True))
        idle(h)
        assert file.read_bytes()==raw and file.stat().st_mtime_ns == saved
        assert not list(cache.glob("*.tmp"))
    print("PASS: silent initialization, no scan on open/save/refresh, stop and page-close rollback")
    with session(exe,base,root) as h:
        panel(h,state,"已读取本地索引")
        assert "Original" in h.screen and "Changed" not in h.screen
        assert file.stat().st_mtime_ns == saved
        h.rebuild()
        h.see({"Changed","App","Leaf"})
        assert file.read_bytes() != raw
        # Same cursor, new revision. Only the editor view should change.
        new = snapshot(1,main,"App",2,"int App(){return NewWord();}")
        h.send("winc/selectionChanged",dict(document=1,revision=2,selections=new["selections"]))
        quiet(h)
        h.click("live")
        assert h.take("winc/watchSelection")["params"]["enabled"]
        h.send("winc/selectionChanged",dict(document=1,revision=2,selections=new["selections"]))
        h.send(id=h.take("winc/getEditor")["id"],result=new)
        h.see({"Changed","App","NewWord"})
        assert b"NewWord" not in file.read_bytes()
        h.click("live")
        assert h.take("winc/watchSelection")["params"]["enabled"] is False
        h.see({"Changed","App","NewWord"},"跟随光标")
        close(h)
    with session(exe,base,root) as h:
        cold_jump(h, snapshot(1, main,"Leaf"), at(leaf,2,5))
        quiet(h)
    print("PASS: process restart keeps old symbols until manual rebuild, active buffer overlay, cold shortcut")
    good = json.loads(file.read_bytes())
    bad_file = json.loads(file.read_bytes())
    bad_file["files"][0][0] = "../not_allowed.c"
    duplicate = dict(good, files=good["files"] + [good["files"][0]])
    invalid_macro = dict(good, macros={good["files"][0][0]: [["BROKEN", 0, 1]]})
    bad_decls = dict(good, declarations={"unknown.h": [[["f", 1, 1], False]]})
    for bad in [b'{', json.dumps(dict(good,format=0)).encode(),
                json.dumps(duplicate).encode(), json.dumps(invalid_macro).encode(),
                json.dumps(bad_decls).encode(),
                json.dumps(dict(good, root="another")).encode(), json.dumps(bad_file).encode()]:
        file.write_bytes(bad)
        with session(exe,base,root) as h:
            panel(h,state,"索引无法读取")
            assert "index-diagnostics" in h.screen and "index-rebuild" in h.screen
            quiet(h)
            assert file.read_bytes()==bad
    with session(exe,base,root) as h:
        panel(h,state,"索引无法读取")
        h.click("index-rebuild")
        h.see({"Changed","App","Leaf"})
        h.scope("lib")
        h.rebuild()
        h.see({"App","Leaf"})
        assert json.loads(file.read_bytes())["scope"]==["lib"]
        # Simulate a directory disappearing after the confirmed selection.
        (root/"missing").mkdir()
        h.scope("missing")
        (root/"missing").rmdir()
        h.click("reindex")
        h.see({"App","Leaf"},"保留原索引")
    with session(exe,base,root) as h:
        panel(h,state,"已读取本地索引")
        assert "Changed" not in h.screen and "lib" in h.screen
        h.scope("")
        h.rebuild()
        h.see({"Changed","App","Leaf"})
    print("PASS: persistent folder filter, failed rebuild rollback, reset to all")
    print("PASS: corruption / schema mismatch / different workspace / path escape fail closed, explicit recovery")


def cross_folder_graph(exe, base):
    """Exercise a complete graph with just the center buffer open."""
    root = base / "workspace"
    main = put(root, "app/sample.c", "int sample_input(void) {\n    return read_channel();\n}\n")
    driver = put(root, "drivers/input.c", "int read_channel(void) { return 1; }\n")
    put(root, "app/scheduler.c", "void schedule(void) { update_display(); }\n")
    put(root, "other/spare.c", "void unrelated(void) { sample_input(); }\n")
    definitions = [
        ("poll_input", "void poll_input(void)"),
        ("on_change", "CREATE_CALLBACK(on_change)"),
        ("update_display", "FUNC(void, CODE) update_display(void)"),
        ("record_sample", "STATIC void record_sample(void)"),
        ("run_selftest", "void run_selftest(void)"),
    ]
    edges = []
    for name, signature in definitions:
        text = signature + " {\n    sample_input();\n}\n"
        path = put(root, f"app/{name}.c", text)
        edges.append((name, at(path, 1, signature.index(name) + 1), at(path, 2, 5)))
    edges.append(("read_channel", at(driver, 1, 5), at(main, 2, 12)))
    expected = {"sample_input", *(name for name, *_ in edges)}
    state = snapshot(1, main, "sample_input")
    with session(exe, base, root) as h:
        panel(h, state, "建立工程索引")
        h.scope("app;drivers")
        h.rebuild()
        h.take("winc/render", lambda _: "工程索引完成" in h.screen and "on_change" in h.screen)
        h.send("winc/pageResized", {"page": "explore", "width": 728})
        h.see(expected)
        h.click("lock")
        h.see(expected, "已锁定")
        for name, definition, site in edges:
            for action, position in [("go", definition), ("site", site)]:
                press(h.plugin, h.graph, name, action)
                h.jump(position)
                h.see(expected, "已锁定")
        press(h.plugin, h.graph, "update_display", "fold")
        h.see(expected | {"schedule"}, "已锁定")
        close(h)
    with session(exe, base, root) as h:
        cold_jump(h, snapshot(1, main, "read_channel"), at(driver, 1, 5))
        quiet(h)
    print("PASS: five callers, one callee, six definitions and call sites, second level, restart")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe",type=Path,required=True)
    args = parser.parse_args()
    exe = args.exe.resolve(strict=True)
    # This test launches the binary without arguments. Only the packaged
    # lite binary has an adjacent non-subscribing manifest.
    path = exe.parent / "plugin.json"
    if path.exists():
        spec = json.loads(path.read_text(encoding="utf8"))
        assert not spec["main"].get("documents") and not spec["main"].get("patterns")
    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp).resolve()
        tests(exe, base)
        cross_folder_graph(exe, base)
