"""Exercise the packaged reader with an isolated index, editor and Winc pipe."""
import argparse
import json
from pathlib import Path
import tempfile

from compat_smoke import capture, check
from index_smoke import names, put, snapshot
from smoke import spot
from macro_smoke import host, start
from manual_smoke import quiet


def node(h, key):
    def find(nodes):
        for n in nodes:
            if n.get('id') == key:
                return n
            result = find(n.get('children', []))
            if result:
                return result
    return find(json.loads(h.screen))


def query(h, text, external=None):
    h.send("winc/input", dict(page="explore", id="symbol-query", value=text))
    if external:
        read = h.take("winc/readFile")
        assert Path(read["params"]["path"]) == external
        h.send(id=read["id"], result={"text": external.read_text(encoding="utf8")})
    h.take("winc/render", lambda _: node(h, "symbol-tree") and node(h, "preview-symbol")
           and (not external or "Workspace file" in h.screen or "工作区文件" in h.screen))
    return [item["text"] for item in node(h, "symbol-tree")["items"]]


def exercise(exe, base, locale):
    zh = locale == "zh-CN"
    root = base / "project"
    main = put(root, "src/main.c", "void Run(void){ PowerCycle(); }\nint stale;\n")
    power = put(root, "src/power.c", "void PowerCycle(void){}\nvoid CyclePower(void){}\n")
    monitor = put(root, "src/power_monitor.c", "int Power_gIpaMonitor;\nint Power_gIpaMonitorStartRx;\nint Power_gIpaMonitorStartUs;\n")
    header = put(root, "include/power.h", "#define MAX_POWER 7\ntypedef struct {int v;} Motor;\nextern Motor g_motor;\n")
    state = snapshot(1, main, "Run", text="void Run(void){ PowerCycle(); }\nint unsaved;\n")
    with host(base, root, exe, locale=locale) as h:
        start(h, state, "建立工程索引" if zh else "Build index")
        h.click("reindex")
        h.take("winc/render", lambda _: ("工程索引完成" if zh else "Index ready") in h.screen)
        h.click("lock")
        h.take("winc/render")
        pinned = names(h.graph)
        assert spot(h.graph, "Run")["id"].endswith("-root")
        h.click("symbols")
        h.take("winc/render", lambda _: node(h, "symbol-tree"))
        labels = {s["text"] for s in node(h, "symbol-tree")["items"]}
        assert "stale" not in labels and "unsaved" in labels
        h.send("winc/pageResized", dict(page="explore", width=624, height=950))
        h.take("winc/render", lambda _: node(h,"only-variables"))
        h.click("only-variables")
        h.take("winc/render", lambda _: node(h,"symbol-filter")["value"] == 5)
        assert [s["text"] for s in node(h,"symbol-tree")["items"]] == ["unsaved"]
        h.click("only-variables")
        h.take("winc/render", lambda _: node(h,"symbol-filter")["value"] == 0)
        assert {s["text"] for s in node(h,"symbol-tree")["items"]} == labels
        assert node(h,"symbol-exact")["subtle"] is False
        assert query(h, "$Power_gIpaMonitor", monitor) == ["Power_gIpaMonitor"]
        assert node(h, "symbol-filter")["value"] == 5
        for partial in ("$Power_gIpaMon", "$power_gIpaMonitor"):
            h.send("winc/input", dict(page="explore", id="symbol-query", value=partial))
            h.take("winc/render", lambda _: ("没有同名符号" if zh else "No exact match") in h.screen)
            assert not node(h, "symbol-tree") and not node(h, "preview-symbol")
        assert query(h, "$Power_gIpaMonitor", monitor) == ["Power_gIpaMonitor"]
        h.click("symbol-prefix")
        read = h.take("winc/readFile")
        assert Path(read["params"]["path"]) == monitor
        h.send(id=read["id"], result={"text": monitor.read_text(encoding="utf8")})
        h.take("winc/render", lambda _: node(h, "symbol-tree") and ("工作区文件" if zh else "Workspace file") in h.screen)
        assert [item["text"] for item in node(h, "symbol-tree")["items"]] == [
            "Power_gIpaMonitor", "Power_gIpaMonitorStartRx", "Power_gIpaMonitorStartUs"]
        h.send("winc/pageResized", dict(page="explore", width=256, height=800))
        h.take("winc/render", lambda _: node(h, "symbol-match") and node(h,"symbol-match")["value"] == 1)
        h.send("winc/change", dict(page="explore",id="symbol-match",property="value",value=2))
        read = h.take("winc/readFile")
        h.send(id=read["id"], result={"text": monitor.read_text(encoding="utf8")})
        h.take("winc/render", lambda _: node(h, "symbol-tree") and ("工作区文件" if zh else "Workspace file") in h.screen)
        assert node(h, "symbol-match")["value"] == 2
        assert query(h, "power cycle(", power) == ["PowerCycle", "CyclePower"]
        for key, name in [("down", "CyclePower"), ("up", "PowerCycle")]:
            h.send("winc/key", dict(page="explore", id="symbol-query", key=key))
            read = h.take("winc/readFile")
            assert Path(read["params"]["path"]) == power
            h.send(id=read["id"], result={"text": power.read_text(encoding="utf8")})
            h.take("winc/render", lambda _: node(h, "preview-symbol")["text"] == name
                   and ("工作区文件" if zh else "Workspace file") in h.screen)
        assert pinned == names(h.graph)
        assert spot(h.graph, "Run")["id"].endswith("-root")
        assert ("已锁定" if zh else "Locked") in h.graph["source"]
        old = node(h, "symbol-tree")["items"][0]["id"]
        assert query(h, "#max", header) == ["MAX_POWER"]
        assert node(h,"preview-meta")["spans"][0]["text"] == ("宏" if zh else "Macro")
        assert query(h, "@motor", header) == ["Motor"]
        assert set(query(h, "$motor", header)) == {"g_motor", "Motor.v"}
        assert query(h, "$g_motor", header) == ["g_motor"]
        assert node(h, "preview-type")
        def preview_lines():
            card = node(h, "graph-peek")
            assert "maxHeight" not in card and node(h, "preview-references") and node(h, "open")
            lines, = [n for n in card["children"] if n.get("id", "").startswith("preview-lines-")]
            assert lines["maxHeight"] > 0
            target, = [n for n in lines["children"] if n.get("selected")]
            spans = target["children"][0]["spans"]
            assert any(isinstance(s,dict) and s.get("underline") and
                       s.get("text") == node(h, "preview-symbol")["text"] for s in spans)
            return lines["id"]
        initial = preview_lines()
        assert "Global variable" in h.screen or "全局变量" in h.screen
        h.click("preview-type")
        read = h.take("winc/readFile")
        h.send(id=read["id"], result={"text": header.read_text(encoding="utf8")})
        h.take("winc/render", lambda _: node(h, "preview-symbol")["text"] == "Motor" and "typedef" in h.screen)
        assert preview_lines() != initial
        h.send("winc/input", dict(page="explore", id="symbol-query", value="?["))
        # The 256-wide graph also contains width="512" while the search is pending.
        error = "表达式无效或过于复杂，查询限 512 字节。" if zh else "Invalid or too complex pattern. Limit queries to 512 bytes."
        h.take("winc/render", lambda _: error in h.screen and not node(h, "symbol-tree"))
        h.send("winc/click", dict(page="explore", id="symbol-tree", item=old))
        quiet(h, .1)
        assert query(h, "?^cycle.*ower$", power) == ["CyclePower"]
        q = capture(h.user)
        h.send("winc/submit", dict(page="explore", id="symbol-query", value="?^cycle.*ower$"))
        check(q, power, 2, 6)
        h.take("winc/render", lambda _: not node(h, "symbol-query"))
    cache = base / "project.codescope" / "index.json"
    data = json.loads(cache.read_bytes())
    assert data["format"] == 4 and "unsaved" not in cache.read_text(encoding="utf8")
    with host(base, root, exe, locale=locale) as h:
        start(h, state, "已读取本地索引" if zh else "Index loaded")
        h.click("symbols")
        h.take("winc/render", lambda _: node(h, "symbol-tree"))
        h.send("winc/pageResized", dict(page="explore", width=624, height=950))
        h.take("winc/render", lambda _: node(h, "symbol-contains"))
        h.click("symbol-contains")
        h.take("winc/render", lambda _: node(h, "symbol-contains")["subtle"] is False)
        assert set(query(h, "$motor", header)) == {"g_motor", "Motor.v"}
        assert query(h, "$g_motor", header) == ["g_motor"]
        assert node(h, "preview-type")
        h.click("outline")
        h.take("winc/render", lambda _: node(h, "symbol-outline-query"))
        assert node(h, "symbol-outline-query")["value"] == ""
        assert [s["text"] for s in node(h, "symbol-tree")["items"]] == ["Run", "unsaved"]
        edited = snapshot(1, main, "Edited", 2, "void Edited(void) {}")
        h.send("winc/selectionChanged", {k: v for k, v in edited.items() if k != "text"})
        read = h.take("winc/getEditor")
        h.send(id=read["id"], result=edited)
        h.take("winc/render", lambda _: node(h, "symbol-tree") and "Edited" in h.screen)
        assert [s["text"] for s in node(h, "symbol-tree")["items"]] == ["Edited"]
        h.click("auto-preview")
        h.take("winc/render", lambda _: node(h, "preview-symbol"))
        assert node(h, "preview-symbol")["text"] == "Edited"
        h.send("winc/workspaceChanged", dict(path=str(base / "other")))
        h.take("winc/render", lambda _: not node(h, "symbol-tree"))
        assert "Edited" not in h.screen and "g_motor" not in h.screen
    data.pop("symbols")
    data["format"] = 3
    cache.write_text(json.dumps(data), encoding="utf8")
    with host(base, root, exe, locale=locale) as h:
        start(h, state, "已读取本地索引" if zh else "Index loaded")
        h.click("symbols")
        h.take("winc/render", lambda _: node(h, "symbol-tree"))
        assert ("类型、变量" if zh else "include types") in h.screen
        h.send("winc/pageResized", dict(page="explore", width=624, height=950))
        h.take("winc/render", lambda _: node(h, "symbol-contains"))
        h.click("symbol-contains")
        h.take("winc/render", lambda _: node(h, "symbol-contains")["subtle"] is False)
        assert query(h, "power cycle(", power) == ["PowerCycle", "CyclePower"]
        h.click("reindex")
        h.take("winc/render", lambda _: node(h, "index-progress"))
        # The retained query refreshes its selection after the new index is committed.
        read = h.take("winc/readFile")
        assert Path(read["params"]["path"]) == power
        h.send(id=read["id"], result={"text": power.read_text(encoding="utf8")})
        h.take("winc/render", lambda _: node(h, "symbol-tree") and not node(h, "index-progress")
               and ("工作区文件" if zh else "Workspace file") in h.screen
               and ("类型、变量" if zh else "include types") not in h.screen)
        assert set(query(h, "$motor", header)) == {"g_motor", "Motor.v"}
    print("PASS: reader filters, regex, type, pinned graph, Enter, live outline, isolated cache and v3 migration", locale)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path, required=True)
    args = parser.parse_args()
    for language in ("en-US", "zh-CN"):
        with tempfile.TemporaryDirectory() as folder:
            exercise(args.exe.resolve(), Path(folder).resolve(), language)
