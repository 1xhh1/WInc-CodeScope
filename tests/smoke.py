"""Exercise the built Win32 plugin through its real framed stdio protocol."""
import argparse
import json
import os
from pathlib import Path
import queue
import subprocess
import threading
import time
import xml.etree.ElementTree as ET

ROOT = Path(__file__).resolve().parents[1]
DEMO = ROOT / "demo"
FILES = {1: DEMO / "src/main.rs", 2: DEMO / "src/motor.rs"}


class Peer:
    def __init__(self, exe, cwd, env=None):
        self.messages = queue.Queue()
        self.proc = subprocess.Popen(exe if isinstance(exe,list) else [exe], stdin=subprocess.PIPE, stdout=subprocess.PIPE, cwd=cwd, env=env)
        threading.Thread(target=self.reader, daemon=True).start()

    def reader(self):
        try:
            while True:
                headers = {}
                while True:
                    line = self.proc.stdout.readline()
                    if not line:
                        return
                    if not line.strip():
                        break
                    k, v = line.decode().strip().split(":", 1)
                    headers[k.lower()] = v.strip()
                self.messages.put(json.loads(self.proc.stdout.read(int(headers["content-length"]))))
        finally:
            self.messages.put(None)

    def send(self, method=None, params=None, **kw):
        if method:
            kw.update(method=method, params=params if method == "shutdown" else params or {})
        data = json.dumps(dict(jsonrpc="2.0", **kw), ensure_ascii=False).encode()
        self.proc.stdin.write(f"Content-Length: {len(data)}\r\n\r\n".encode() + data)
        self.proc.stdin.flush()

    def get(self, timeout=10):
        msg = self.messages.get(timeout=timeout)
        assert msg is not None, ("early exit", self.proc.poll())
        return msg

    def wait(self, method):
        for _ in range(50):
            msg = self.get()
            if msg.get("method") == method:
                return msg
        raise AssertionError(method)

    def close(self):
        self.proc.stdin.close()
        try:
            self.proc.wait(4)
        except subprocess.TimeoutExpired:
            self.proc.kill()
            self.proc.wait()


def rpc(ra, method, params):
    rpc.counter += 1
    ra.send(method, params, id=rpc.counter)
    while True:
        msg = ra.get(25)
        if "method" in msg:
            if "id" in msg:
                result = None
                if msg["method"] == "workspace/configuration":
                    result = [None] * len(msg["params"]["items"])
                ra.send(id=msg["id"], result=result)
        elif msg.get("id") == rpc.counter:
            assert "error" not in msg, msg
            return msg["result"]


rpc.counter = 0


def snapshot(doc, line, column):
    point = dict(line=line, column=column)
    return dict(document=doc, revision=1, language="rust", path=str(FILES[doc]),
                text=FILES[doc].read_text(encoding="utf8"), selections=[dict(start=point, end=point)])


def node(msg, name):
    return next(x for x in msg["params"]["nodes"] if x.get("id") == name)


def chart(render):
    graph = node(render, "relationships")
    root = ET.fromstring(graph["source"])
    assert root.tag == "{http://www.w3.org/2000/svg}svg"
    w, h = graph["width"], graph["height"]
    assert root.attrib["viewBox"] == f"0 0 {w} {h}"
    assert int(root.attrib["width"]) == 2 * w
    assert int(root.attrib["height"]) == 2 * h
    assert len({s["id"] for s in graph["hotspots"]}) == len(graph["hotspots"])
    return graph


def spot(graph, name, action="go"):
    # Derive the key from a real rendered hotspot, never assume LSP reply order.
    hit, = [s for s in graph["hotspots"]
            if s["id"].startswith("go-") and s["tooltip"].startswith(name + "  ")]
    key = action + hit["id"][2:]
    return next(s for s in graph["hotspots"] if s["id"] == key)


def press(plugin, graph, name, action="go"):
    target = spot(graph, name, action)
    # Winc scales both the drawn image and the hotspot in logical pixels.
    x, y = [target[pos] + target[size] / 2 for pos, size in (("x", "w"), ("y", "h"))]
    hits = [s["id"] for s in graph["hotspots"]
            if s["x"] <= x < s["x"] + s["w"] and s["y"] <= y < s["y"] + s["h"]]
    assert hits == [target["id"]]
    plugin.send("winc/click", {"page": "explore", "tab": 9, "id": hits[0]})


def next_message(plugin, method):
    msg = plugin.get()
    assert msg["method"] == method, (method, msg["method"])
    return msg


def settled(plugin):
    for _ in range(5):
        render = next_message(plugin, "winc/render")
        if not any(n["type"] == "progress" for n in render["params"]["nodes"]):
            return render
    raise AssertionError("no settled diagram")


def embedded(plugin, save):
    plugin.send("winc/workspaceChanged", {})
    assert not plugin.wait("winc/watchSelection")["params"]["enabled"]
    plugin.wait("winc/render")
    # In-memory snapshots only. No access to the user's source files.
    sources = {
        "sample.c": "s16_t sample_input(void) { return read_channel(); }",
        "events.c": "CREATE_CALLBACK(on_change) { sample_input(); }",
        "channel.c": "s16_t read_channel(void) { return Read_ADC(); }",
        "motor.c": "FUNC(void, APP_CODE) Motor_Control(void) { sample_input(); }",
        "telemetry.c": ("FUNC(Std_ReturnType, APP_CODE) ReadTemp(\n"
                        "    P2VAR(uint16, AUTOMATIC, APP_DATA) value) { sample_input(); }"),
        "adc.c": "s16_t Read_ADC(void) { return 0; }",
    }
    for doc, (file, text) in enumerate(sources.items(), 20):
        plugin.send("winc/documentOpened", dict(document=doc, revision=1, language="c",
                                               path=str(DEMO / file), text=text))
    plugin.send("winc/pageResized", dict(page="explore", width=686, height=820))
    # Consume the resize of the initially empty view before testing the C
    # selection. C/C++ deliberately do not request lspServers on this path.
    next_message(plugin, "winc/render")
    plugin.send("winc/selectionChanged", {"document": 20, "selections": [{"end": {"line": 1, "column": 10}}]})
    graph = chart(settled(plugin))
    target = "sample_input"
    caller = "on_change"
    callee = "read_channel"
    assert spot(graph, caller)["x"] < spot(graph, target)["x"] < spot(graph, callee)["x"]
    names = {s["tooltip"].split("  ")[0] for s in graph["hotspots"] if s["id"].startswith("go-")}
    assert names == {target, caller, callee, "Motor_Control", "ReadTemp"}, names
    assert all(name in graph["source"] for name in names)
    if save:
        save.mkdir(exist_ok=True, parents=True)
        (save / "wide.svg").write_text(graph["source"], encoding="utf8")
    plugin.send("winc/click", {"id": "lock"})
    graph = chart(settled(plugin))
    press(plugin, graph, callee, "fold")
    graph = chart(settled(plugin))
    assert spot(graph, "Read_ADC")["x"] > spot(graph, callee)["x"]
    if save:
        (save / "expanded.svg").write_text(graph["source"], encoding="utf8")
    press(plugin, graph, caller)
    jump = next_message(plugin, "winc/openFile")["params"]
    assert jump == dict(view="text", path=str(DEMO / "events.c"), line=1, column=17), jump
    graph = chart(settled(plugin))
    plugin.send("winc/selectionChanged", {"document": 21, "selections": [{"end": {"line": 1, "column": 17}}]})
    time.sleep(0.28)
    plugin.send("winc/pageResized", dict(page="explore", width=305, height=650))
    graph = chart(settled(plugin))
    assert graph["width"] == 305 and "已锁定" in graph["source"]
    assert spot(graph, caller)["y"] < spot(graph, target)["y"] < spot(graph, callee)["y"]
    assert "Read_ADC" in graph["source"]
    if save:
        (save / "narrow.svg").write_text(graph["source"], encoding="utf8")
    press(plugin, graph, "Read_ADC")
    assert next_message(plugin, "winc/openFile")["params"] == dict(
        view="text", path=str(DEMO / "adc.c"), line=1, column=7)
    graph = chart(settled(plugin))
    press(plugin, graph, callee, "fold")
    graph = chart(settled(plugin))
    assert "Read_ADC" not in graph["source"]
    press(plugin, graph, target)
    assert next_message(plugin, "winc/openFile")["params"] == dict(
        view="text", path=str(DEMO / "sample.c"), line=1, column=7)
    settled(plugin)
    plugin.send("winc/click", {"id": "layout"})
    rows = node(settled(plugin), "calls")["children"]
    child = next(c for row in rows for c in row.get("children", [])
                 if c["type"] == "link" and c["text"].endswith("ReadTemp"))
    plugin.send("winc/click", {"page": "explore", "id": child["id"]})
    jump = next_message(plugin, "winc/openFile")["params"]
    assert jump["column"] == sources["telemetry.c"].index("ReadTemp") + 1, jump
    settled(plugin)
    print("PASS: C macros / SVG hotspot navigation / narrow / lock / list")


def test(plugin, analyzer, save=None):
    plugin.send("winc/initialize", {"protocol": 1,"locale":"zh-CN", "capabilities": {"nodeProperties": {
        "svg": ["id", "key", "source", "alt", "width", "height", "hotspots"]}}})
    plugin.send("winc/pageOpened", {"page": "explore", "tab": 9, "width": 710, "height": 800})
    assert plugin.wait("winc/watchSelection")["params"]["enabled"]
    plugin.send("winc/documentOpened", snapshot(2, 3, 18))
    if not analyzer:
        plugin.send("winc/documentOpened", snapshot(1, 1, 1))
    plugin.send("winc/selectionChanged", snapshot(2, 3, 18))
    servers = plugin.wait("winc/lspServers")
    assert servers["params"]["document"] == 2
    if analyzer:
        uri = DEMO.as_uri()
        rpc(analyzer, "initialize", {
            "processId": os.getpid(), "rootUri": uri,
            "workspaceFolders": [dict(uri=uri, name="demo")],
            "capabilities": {"textDocument": {"callHierarchy": {"dynamicRegistration": False}},
                             "workspace": {"didChangeWatchedFiles": {"dynamicRegistration": True}}},
            "initializationOptions": {"checkOnSave": False, "files": {"watcher": "client"},
                                      "cargo": {"sysroot": None, "buildScripts": {"enable": False}},
                                      "procMacro": {"enable": False}, "rustup": {"autoInstall": False}},
        })
        analyzer.send("initialized")
        for path in FILES.values():
            analyzer.send("textDocument/didOpen", {"textDocument": dict(
                uri=path.as_uri(), languageId="rust", version=1, text=path.read_text(encoding="utf8"))})
        plugin.send(id=servers["id"], result={"servers": [{"name": "rust-analyzer", "encoding": "utf-16"}]})
        for _ in range(3):
            request = plugin.wait("winc/lspRequest")
            q = request["params"]
            args = q["params"]
            if q["method"].startswith("textDocument/"):
                args["textDocument"] = {"uri": FILES[q["document"]].as_uri()}
            else:
                assert args["item"]["uri"] == FILES[q["document"]].as_uri(), args
            for _ in range(40):
                result = rpc(analyzer, q["method"], args)
                if result:
                    break
                time.sleep(0.35)
            print(q["method"], "=>", [x.get("from", x.get("to", x))["name"] for x in result or []], flush=True)
            assert result, (q, result)
            plugin.send(id=request["id"], result=dict(result=result, encoding="utf-16", server="rust-analyzer"))
    else:
        plugin.send(id=servers["id"], result={"servers": []})
    render = settled(plugin)
    graph = chart(render)
    assert '"type": "code"' not in json.dumps(render)
    caller = "on_timer_tick"
    assert spot(graph, caller)["x"] < spot(graph, "motor_control")["x"] < spot(graph, "clamp_duty")["x"]
    assert spot(graph, "proportional")["x"] == spot(graph, "clamp_duty")["x"]

    def reply_file():
        if analyzer:
            read = next_message(plugin, "winc/readFile")
            assert Path(read["params"]["path"]) == FILES[1]
            plugin.send(id=read["id"], result={"text": FILES[1].read_text(encoding="utf8")})

    press(plugin, graph, caller)
    reply_file()
    opened = next_message(plugin, "winc/openFile")["params"]
    assert Path(opened["path"]) == FILES[1] and opened["line"] == 10 and opened["column"] == 4, opened
    assert opened["view"] == "text"
    graph = chart(settled(plugin))
    press(plugin, graph, caller, "peek")
    reply_file()
    for _ in range(3):
        preview = plugin.get()
        assert preview["method"] == "winc/render", preview
        if "fn on_timer_tick" in str(preview):
            break
    assert "fn on_timer_tick" in str(preview)
    plugin.send("winc/click", {"page": "explore", "id": "close"})
    graph = chart(settled(plugin))
    if not analyzer:
        press(plugin, graph, caller, "fold")
        pending = next_message(plugin, "winc/lspServers")
        assert pending["params"]["document"] == 1
        plugin.send(id=pending["id"], result={"servers": []})
        next_message(plugin, "winc/render")
        graph = chart(settled(plugin))
        assert spot(graph, "main")["x"] < spot(graph, caller)["x"]
        press(plugin, graph, caller, "fold")
        assert ">main<" not in chart(settled(plugin))["source"]
        plugin.send("winc/click", {"id": "history"})
        assert len(node(settled(plugin), "trail")["items"]) == 1
        plugin.send("winc/action", {"action": "mark"})
        get = plugin.wait("winc/getEditor")
        plugin.send(id=get["id"], result=snapshot(2, 3, 18))
        colors = [plugin.wait("winc/setColors")["params"] for _ in range(2)]
        assert {c["document"] for c in colors} == {1, 2}
        assert all(c["data"] and len(c["data"]) % 4 == 0 for c in colors), colors
        plugin.send("winc/click", {"id": "clear"})
        assert all(not plugin.wait("winc/setColors")["params"]["data"] for _ in range(2))

        def move(doc, line, col):
            plugin.send("winc/selectionChanged", snapshot(doc, line, col))
            req = plugin.wait("winc/lspServers")
            assert req["params"]["document"] == doc
            plugin.send(id=req["id"], result={"servers": []})
            for _ in range(4):
                update = plugin.wait("winc/render")
                if not any(n["type"] == "progress" for n in update["params"]["nodes"]):
                    return node(update, "trail")
            raise AssertionError("no settled render")

        trail = move(1, 10, 4)
        assert trail["items"][0]["items"][0]["text"] == "on_timer_tick", trail
        plugin.send("winc/click", {"page": "explore", "id": "back"})
        home = plugin.wait("winc/openFile")["params"]
        assert Path(home["path"]) == FILES[2] and home["line"] == 2
        move(2, 2, 8)
        trail = move(2, 8, 4)
        assert [x["text"] for x in trail["items"][0]["items"]] == ["on_timer_tick", "proportional"], trail
        embedded(plugin, save)
    plugin.send("winc/exit")
    assert plugin.proc.wait(5) == 0


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path, default=ROOT / "plugins/codescope/codescope.exe")
    parser.add_argument("--ra", type=Path)
    parser.add_argument("--save", type=Path, help="Export diagrams rendered from the small C fixture")
    opts = parser.parse_args()
    plugin = Peer(opts.exe.resolve(), ROOT)
    ra = Peer(opts.ra.resolve(), DEMO) if opts.ra else None
    try:
        test(plugin, ra, opts.save)
        print("PASS: rust-analyzer" if ra else "PASS: offline / cross-file / expansion / preview / colors / branches")
    finally:
        plugin.close()
        if ra:
            try:
                rpc(ra, "shutdown", None)
                ra.send("exit")
            finally:
                ra.close()
