"""Winc 0.4.0 only. Use a private Windows pipe, never the user's editor."""
import argparse
import ctypes as ct
from ctypes import wintypes as wt
import os
from pathlib import Path
import queue
import tempfile
import threading
import time
import uuid

from index_smoke import Harness, Peer, ROOT, names, press, put, snapshot

kernel = ct.WinDLL("kernel32", use_last_error=True)
create = kernel.CreateNamedPipeW
create.restype = wt.HANDLE
create.argtypes = [wt.LPCWSTR, wt.DWORD, wt.DWORD, wt.DWORD, wt.DWORD, wt.DWORD, wt.DWORD, wt.LPVOID]
connect = kernel.ConnectNamedPipe
connect.argtypes = [wt.HANDLE, wt.LPVOID]
for call in (kernel.ReadFile, kernel.WriteFile):
    call.argtypes = [wt.HANDLE, wt.LPVOID, wt.DWORD, ct.POINTER(wt.DWORD), wt.LPVOID]
kernel.CloseHandle.argtypes = [wt.HANDLE]


def capture(user, role="app", answer=b"ok\n", delay=0):
    """Single frame. Use a fresh pipe before and after each input."""
    handle = create(rf"\\.\pipe\winc-{user}-{role}", 3, 8, 255, 4096, 4096, 0, None)
    assert handle != wt.HANDLE(-1).value, ct.get_last_error()
    result = queue.Queue()

    def read(n):
        buf = ct.create_string_buffer(n)
        count = wt.DWORD()
        assert kernel.ReadFile(handle, buf, n, ct.byref(count), None)
        assert count.value == n
        return buf.raw

    def serve():
        try:
            assert connect(handle, None) or ct.get_last_error() == 535
            size = int.from_bytes(read(8), "little")
            assert 0 < size <= 4096
            data = read(size)
            prefix = b"winc-open 1\n"
            assert data.startswith(prefix)
            path, line, column, end = data[len(prefix):].split(b"\0")
            assert end == b""
            if delay:
                time.sleep(delay)
            if answer:
                written = wt.DWORD()
                assert kernel.WriteFile(handle, answer, len(answer), ct.byref(written), None)
            result.put((Path(path.decode()), int(line) + 1, int(column) + 1))
        except Exception as e:
            import traceback
            result.put((traceback.format_exc(), ct.get_last_error()))
        finally:
            kernel.CloseHandle(handle)

    threading.Thread(target=serve, daemon=True).start()
    return result


def check(q, path, line, col):
    item = q.get(timeout=4)
    assert item == (path, line, col), (item, path, line, col)


def start(h, root, state, expected, scope=None):
    h.send("winc/initialize", dict(protocol=1,locale="zh-CN", version="0.4.0", workspace={"path": str(root)}))
    h.send("winc/pageOpened", dict(page="explore", width=720))
    h.authorize()
    # The default manifest has no document subscriptions.
    h.send("winc/selectionChanged", {k:v for k,v in state.items() if k != "text"})
    req = h.take("winc/getEditor")
    assert req["params"] == {"text":True}
    h.send(id=req["id"], result=state)
    h.take("winc/render", lambda _: h.graph and "建立工程索引" in h.screen)
    if scope:
        h.scope(scope)
    h.rebuild()
    h.take("winc/render", lambda _: h.graph and names(h.graph) == expected
           and "工程索引完成" in h.screen, timeout=240)


def exercise(h, root, user):
    main = put(root, "main.c", "int Center(void){\n return Leaf();\n}")
    leaf = put(root, "传感器/温度.c", "\ufeff/*测🚀*/ int Leaf(void){return 7;}")
    parent = put(root, "parent.c", "void Parent(){Center();}")
    expected = {"Parent", "Center", "Leaf"}
    start(h, root, snapshot(1, main, "Center"), expected)
    for name, kind, path, line, col in [
        ("Leaf", "go", leaf, 1, 12), ("Leaf", "site", main, 2, 9),
        ("Parent", "go", parent, 1, 6), ("Center", "go", main, 1, 5),
    ]:
        pipe = capture(user, str(os.getpid()) if name == "Center" else "app", delay=0.075)
        press(h.plugin, h.graph, name, kind)
        h.see(expected)
        check(pipe, path, line, col)
        time.sleep(.08)
    print("PASS: Winc 0.4.0 graph, definition, caller, call site and both pipe names without openFile")
    # No listener, or a busy listener, must never produce the crashing fallback.
    for mode in ("offline", "busy"):
        if mode == "busy":
            pipe = capture(user, answer=b"busy\n")
        press(h.plugin, h.graph, "Leaf")
        message = h.take("winc/notify")["params"]["message"]
        assert "温度.c:1:12" in message, message
        if mode == "busy":
            check(pipe, leaf, 1, 12)
        req = h.take("winc/readFile")
        assert req["params"]["path"] == str(leaf)
        h.send(id=req["id"], result=dict(text=leaf.read_text(encoding="utf-8-sig")))
        h.see(expected, "工作区文件")
    h.click("close")
    h.see(expected)
    duplicate = put(root, "second.c", "\nint Leaf(){return 42;}")
    h.send("winc/filesChanged", {"files": [str(duplicate)]})
    h.rebuild()
    h.see(expected, "2 处定义")
    h.send("winc/pageClosed", {"page": "explore"})
    h.action(snapshot(1, main, "Leaf"))
    pick = h.take("winc/showPick")
    i = next(i for i, row in enumerate(pick["params"]["items"]) if "second.c" in row["detail"])
    pipe = capture(user)
    h.send(id=pick["id"], result={"index": i})
    check(pipe, duplicate, 2, 5)
    time.sleep(.06)
    h.action(snapshot(1, main, "Leaf"))
    h.send(id=h.take("winc/showPick")["id"], result=None)
    print("PASS: Winc 0.4.0 disconnection, busy host, preview, shortcut chooser, cancellation")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path, required=True)
    args = parser.parse_args()
    user = "codescope-test-" + uuid.uuid4().hex
    with tempfile.TemporaryDirectory() as tmp:
        peer = Peer(args.exe.resolve(), ROOT, env=dict(os.environ, USERNAME=user, LOCALAPPDATA=tmp))
        try:
            h = Harness(peer)
            exercise(h, Path(tmp).resolve(), user)
            h.send("winc/exit")
            assert peer.proc.wait(5) == 0
        finally:
            peer.close()
