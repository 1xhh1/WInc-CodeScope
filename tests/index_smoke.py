"""Black-box test of the packaged process. All disk edits are in a disposable workspace."""
import argparse
import json
import os
from pathlib import Path
from statistics import median
import tempfile
import time

from smoke import Peer, chart, press, spot, ROOT


def put(root, relative, text):
    path = root / relative
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")
    return path


def snapshot(doc, path, word, rev=1, text=None):
    if text is None:
        text = path.read_text(encoding="utf-8-sig")
    pos = text.index(word)
    point = dict(line=text[:pos].count("\n") + 1, column=pos - text.rfind("\n", 0, pos))
    return dict(document=doc, revision=rev, path=str(path), language="cpp" if path.suffix == ".cpp" else "c",
                text=text, selections=[dict(start=point, end=point)])


def names(g):
    return {s["tooltip"].split("  ")[0] for s in g["hotspots"] if s["id"].startswith("go-")}


def at(path, line, column):
    return dict(view="text", path=str(path), line=line, column=column)


class Harness:
    def __init__(self, plugin):
        self.plugin = plugin
        self.graph = None
        self.screen = ""
        self.send = plugin.send

    def take(self, wanted, when=None, timeout=7):
        """Every unexpected request fails, especially unsolicited LSP traffic or opens."""
        end = time.monotonic() + timeout
        while True:
            left = end - time.monotonic()
            assert left > 0, (wanted, self.screen[:240])
            m = self.plugin.get(left)
            method = m["method"]
            if method == "winc/render":
                nodes = m["params"]["nodes"]
                self.screen = json.dumps(nodes, ensure_ascii=False)
                self.graph = chart(m) if any(n.get("id") == "relationships" for n in nodes) else None
            if method == wanted and (not when or when(m)):
                return m
            assert method in {"winc/watchSelection", "winc/render"}, (wanted, method)

    def see(self, expected, label="工程索引完成"):
        self.take("winc/render", lambda _: self.graph is not None and names(self.graph) == expected
                  and label in self.screen)
        return self.graph

    def click(self, key):
        self.send("winc/click", dict(id=key, page="explore"))

    def authorize(self, denied=False):
        req = self.take("winc/watchFiles")
        assert req["params"]["patterns"] == [".codescope-permission-probe"]
        release = self.take("winc/watchFiles")
        assert release["params"] == {"patterns": None}
        if denied:
            self.send(id=req["id"], error={"code": -32001, "message": "denied"})
        else:
            self.send(id=req["id"], result={})
        self.send(id=release["id"], result={})

    def scope(self, value):
        self.click("scope")
        def view():
            return self.take("winc/render", lambda _: '"scope-apply"' in self.screen)["params"]["nodes"]
        def change(node, checked):
            self.send("winc/change", dict(page="explore", id=node["id"], property="value", value=checked))
            return view()
        nodes = view()
        all_box, *folders = [child for n in nodes for child in n.get("children", []) if child["type"] == "checkbox"]
        if value:
            self.click("scope-clear")
            view()
            for name in value.split(";"):
                target, = (n for n in folders if n["tooltip"] == name)
                change(target, True)
        else:
            change(all_box, True)
        self.click("scope-apply")
        self.take("winc/render", lambda _: '"scope-apply"' not in self.screen)

    def rebuild(self):
        self.click("reindex")
        self.take("winc/render", lambda _: "停止索引" in self.screen)

    def action(self, state, full=False):
        self.send("winc/action", {"action": "definition", "context": {"target": "editor"}})
        msg = self.take("winc/getEditor")
        assert msg["params"] == {"text": False}
        self.send(id=msg["id"], result={k: v for k, v in state.items() if k != "text"})
        if full:
            msg = self.take("winc/getEditor")
            assert msg["params"] == {"text": True}
            self.send(id=msg["id"], result=state)

    def jump(self, expected):
        actual = self.take("winc/openFile")["params"]
        assert actual == expected, (actual, expected)

    def check_server(self, source, result=None):
        self.click("semantic")
        msg = self.take("winc/lspServers")
        self.send(id=msg["id"], result={"servers": [{"name": "mock", "encoding": "utf-16"}]})
        req = self.take("winc/lspRequest")
        assert req["params"]["method"] == "textDocument/prepareCallHierarchy"
        if result is None:
            return req
        self.send(id=req["id"], result={"result": [{"uri": source.as_uri(), "name": "Center"}]})
        for method in ("incomingCalls", "outgoingCalls"):
            req = self.take("winc/lspRequest")
            assert req["params"]["method"] == "callHierarchy/" + method
            self.send(id=req["id"], result={"result": result.get(method, []), "encoding": "utf-16"})


def exercise(h, base):
    root = base / "双仓库"
    center = put(root, "app/center.c", "int Center(void){ printf(\"start\"); memset(0,0,0);\n return Leaf();\n}")
    leaf = put(root, "driver/温度.c", "\ufeff/*测🚀*/ int Leaf(void){return 9;}")
    parent = put(root, "lib/other.c", "CREATE_CALLBACK(Parent){ Center(); Center(); }")
    grand = put(root, "lib/upper.c", "void Grand(void){ Parent(); }")
    put(root, "Doc/_backup_old/dup.c", "void Backup(){ Center(); }")
    put(root, "build/dup.c", "int Leaf(void){return 0;}")
    put(root, "elsewhere.c", "STATIC FUNC(int, CODE) Center(void){ return 0; }\nvoid Hidden(){ Center(); }")
    put(root, "other.rs", "fn Unrelated() { Center(); }")
    outside = put(base, "outside.c", "void Foreign(){ Center(); }")
    h.send("winc/initialize", dict(protocol=1,locale="zh-CN", workspace={"path": str(root)}))
    h.send("winc/pageOpened", dict(page="explore", width=720))
    state = snapshot(1, center, "Center")
    h.send("winc/documentOpened", state)
    h.send("winc/selectionChanged", state)
    h.authorize(denied=True)
    h.see({"Center", "Leaf"}, "被拒绝")
    h.click("retry")
    h.authorize()
    h.see({"Center", "Leaf"}, "建立工程索引")
    h.rebuild()
    expected = {"Parent", "Center", "Leaf"}
    graph = h.see(expected)
    assert "索引推测" in h.screen and "Backup" not in h.screen
    assert spot(graph, "Parent")["x"] < spot(graph, "Center")["x"] < spot(graph, "Leaf")["x"]
    assert "2 处调用" in spot(graph, "Parent", "site")["tooltip"]
    press(h.plugin, graph, "Leaf")
    h.jump(at(leaf, 1, 12))
    graph = h.see(expected)
    press(h.plugin, graph, "Leaf", "site")
    h.jump(at(center, 2, 9))
    h.see(expected)
    h.click("lock")
    graph = h.see(expected, "已锁定")
    press(h.plugin, graph, "Parent", "fold")
    expanded = expected | {"Grand"}
    h.see(expanded)
    opened = snapshot(2, parent, "Parent")
    h.send("winc/documentOpened", opened)
    h.send("winc/selectionChanged", opened)
    h.see(expanded, "已锁定")
    h.click("refresh")
    h.see(expanded)
    press(h.plugin, h.graph, "Grand")
    h.jump(at(grand, 1, 6))
    h.see(expanded)
    press(h.plugin, h.graph, "Parent", "fold")
    h.see(expected)
    h.send("winc/selectionChanged", state)
    h.send("winc/documentClosed", {"document": 2})
    h.click("lock")
    h.click("refresh")
    h.see(expected, "当前函数")
    print("PASS: consent / sibling folders / C macros / call sites / lock / unopened expansion")

    # The default C path above accepts no language-server requests. Explicit
    # verification must preserve local results until both directions arrive.
    h.check_server(center, {})
    h.see(expected, "索引推测 · 语言服务返回空结果")
    # A language server can return libc calls on both sides of a hierarchy.
    std = dict(name="printf", uri=(base / "stdio.h").as_uri(),
               selectionRange={"start": dict(line=0, character=0)})
    h.check_server(center, {"incomingCalls": [{"from":std}, {"from": dict(name="Verified", uri=parent.as_uri(),
        selectionRange={"start": dict(line=0, character=16)})}], "outgoingCalls":[{"to":std}]})
    h.see({"Verified", "Center", "Leaf"}, "上游 mock")
    assert "下游 索引推测 · 语言服务返回空结果" in h.screen
    h.click("refresh")
    h.see(expected)
    req = h.check_server(center)
    assert names(h.graph) == expected
    # No reply. The graph must remain interactive through the whole timeout.
    h.send("winc/pageResized", dict(page="explore", width=340))
    h.see(expected, "查询中")
    assert h.take("$/cancelRequest")["params"]["id"] == req["id"]
    assert "超时" in h.take("winc/notify")["params"]["message"]
    h.see(expected)
    h.send(id=req["id"], result={"result": [{"name": "Center", "uri": center.as_uri()}]})
    h.click("refresh")
    h.see(expected)
    print("PASS: no automatic C LSP / empty directions / mixed results / hung server and stale response")

    parent.write_text("void Replacement(){ Center(); }", encoding="utf-8")
    h.send("winc/filesChanged", dict(files=[{"path": str(p)} for p in (parent, outside, parent)]))
    h.send("winc/documentSaved", dict(path=str(parent)))
    time.sleep(.4)
    h.click("refresh")
    h.see(expected)
    h.rebuild()
    updated = {"Replacement", "Center", "Leaf"}
    h.see(updated)
    h.send("winc/documentOpened", snapshot(2, parent, "Buffer", text="void Buffer(){ Center(); }"))
    h.see({"Buffer", "Center", "Leaf"})
    h.send("winc/documentChanged", dict(document=2, baseRevision=1, revision=2, text="void Buffer(){}"))
    h.see({"Center", "Leaf"})
    h.send("winc/documentClosed", dict(document=2))
    h.see(updated)
    parent.unlink()
    h.send("winc/filesChanged", dict(files=[{"path": str(parent)}]))
    h.rebuild()
    h.see({"Center", "Leaf"})
    dup = put(root, "copy/温度.c", "\nint Leaf(void){ return 4; }")
    for _ in range(6):
        h.send("winc/filesChanged", dict(rescan=True))
    h.rebuild()
    h.see({"Center", "Leaf"}, "2 处定义")
    h.send("winc/pageClosed", {"page": "explore"})
    target = snapshot(1, center, "Leaf")
    h.action(target)
    pick = h.take("winc/showPick")
    items = pick["params"]["items"]
    assert len(items) == 2
    choice = next(i for i, item in enumerate(items) if "copy" in item["detail"])
    h.send(id=pick["id"], result={"index": choice})
    h.jump(at(dup, 2, 5))
    h.action(target)
    h.send(id=h.take("winc/showPick")["id"], result=None)
    local = snapshot(3, root / "static.cpp", "Leaf();", text="static int Leaf(){return 1;}\nvoid Test(){Leaf();}")
    h.action(local, full=True)
    h.jump(at(Path(local["path"]), 1, 12))
    print("PASS: manual updates / editor snapshots / delete / rescan / picker / C++ static")

    timings = []
    for _ in range(15):
        start = time.perf_counter()
        h.action(local)
        h.jump(at(Path(local["path"]), 1, 12))
        timings.append((time.perf_counter() - start)*1000)
    print(f"PASS: panel closed, 15 warm shortcut requests including getEditor, median {median(timings):.2f} ms")

    h.action(target)
    old = h.take("winc/showPick")
    new = base / "second"
    next_path = put(new, "main.c", "int Center(){return 1;}")
    put(new, "test.c", "void Fresh(){Center();}")
    h.send("winc/workspaceChanged", {"path": str(new)})
    h.send(id=old["id"], result={"index": 0})
    h.send("winc/pageOpened", dict(page="explore", width=740))
    h.authorize()
    h.rebuild()
    state = snapshot(1, next_path, "Center")
    h.send("winc/documentOpened", state)
    h.send("winc/selectionChanged", state)
    h.see({"Fresh", "Center"})
    h.send("winc/exit")
    assert h.plugin.proc.wait(5) == 0
    print("PASS: workspace isolation and stale selection")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path, required=True)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        peer = Peer(args.exe.resolve(), ROOT, env=dict(os.environ, LOCALAPPDATA=tmp))
        try:
            exercise(Harness(peer), Path(tmp).resolve())
        finally:
            peer.close()
