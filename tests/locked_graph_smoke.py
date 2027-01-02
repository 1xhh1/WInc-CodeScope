"""Run against a real plugin and Winc 0.4's isolated jump pipe."""
from pathlib import Path
import sys
import tempfile

from compat_smoke import capture, check
from index_smoke import names, press, put, snapshot
from macro_smoke import host, start
from reader_smoke import node
from preview_smoke import source_links
from smoke import spot


def exercise(exe, base, colors):
    root = base / "src"
    main = put(root, "main.c", "void Run(){ First(); Second(); }\nvoid Task(){ Run(); }\n")
    driver = put(root, "driver.c", "void First(){ Setup(); }\nvoid Second(){ Finish(); }\n")
    board = put(root, "board.c", "void Setup(){ Write(); }\nvoid Write(){ Last(); }\nvoid Last(){}\nvoid Finish(){}\n")
    direct = {"Run", "Task", "First", "Second"}
    manual = direct | {"Setup", "Write"}
    complete = manual | {"Last", "Finish"}
    with host(base, root, exe, colors, "zh-CN") as h:
        start(h, snapshot(1, main, "Run"), "建立工程索引")
        h.rebuild()
        h.see(direct)
        h.send("winc/pageResized", dict(page="explore", width=636, height=940))
        h.see(direct)
        for key in ("maximize-graph", "lock", "live"):
            h.click(key)
            h.see(direct, "center-file")
        h.click("profile-link")
        h.see(direct, "按条件过滤调用")
        for name, expected in [("First", direct | {"Setup"}), ("Setup", manual)]:
            press(h.plugin, h.graph, name, "fold")
            h.see(expected, "已锁定")

        # Trigger the condition worker while inspecting a closed file. The
        # editor does not move. Even the second render must keep the same eye.
        def preview(word):
            assert node(h, "preview-symbol")["text"] == word
            active = [s for s in h.graph["hotspots"] if s["id"].startswith("peek-")
                      and s["tooltip"].startswith("关闭预览 · ")]
            assert active == [spot(h.graph, word, "peek")]
            assert "已锁定" in h.screen and node(h, "center-file")["spans"][1]["text"] == "main.c"

        def close_write():
            press(h.plugin, h.graph, "Write", "peek")
            h.see(manual, "已锁定")
            assert node(h, "preview-symbol") is None

        def request_write():
            press(h.plugin, h.graph, "Write", "peek")
            request = h.take("winc/readFile")
            assert Path(request["params"]["path"]) == board
            h.see(manual, "已锁定")
            preview("Write")
            return request["id"]

        def reply_file(req):
            h.send(id=req, result={"text": board.read_text()})
            h.see(manual, "工作区文件")
            preview("Write")

        # A completed preview must not blink or read again on either render.
        reply_file(request_write())
        q = capture(h.user)
        h.click(source_links(h.screen, "Last")[0])
        check(q, board, 3, 6)
        h.see(manual, "selected-symbol")
        preview("Write")
        for enabled in [False, True]:
            h.click("profile-link")
            h.see(manual, "工作区文件")
            preview("Write")
            if enabled:
                assert "正在检查条件" in h.screen
                h.see(manual, "按条件过滤调用")
                preview("Write")
                assert "工作区文件" in h.screen
                assert node(h, "selected-symbol")["spans"][0]["text"] == "Last"
                assert "#08665f" in h.screen and "-back" in h.screen
            else:
                assert "按条件过滤调用" not in h.screen and "正在检查条件" not in h.screen
        close_write()

        # Hold the host response until after the worker finishes. Reject
        # unexpected cancellation, duplicate reads and replies after closing.
        for dismiss in (False, True):
            req = request_write()
            h.click("profile-link")
            h.see(manual, "已锁定")
            preview("Write")
            h.click("profile-link")
            for stage in ("正在检查条件", "按条件过滤调用"):
                h.see(manual, stage)
                preview("Write")
            if dismiss:
                press(h.plugin, h.graph, "Write", "peek")
                assert h.take("$/cancelRequest")["params"]["id"] == req
                h.see(manual, "已锁定")
                h.send(id=req, result={"text": board.read_text()})
                h.send("winc/pageResized", dict(page="explore", width=635, height=940))
                h.see(manual, "已锁定")
                assert node(h, "preview-symbol") is None
            else:
                reply_file(req)
                close_write()

        def navigate(word, doc_id, path, line, expected):
            q = capture(h.user)
            press(h.plugin, h.graph, word)
            check(q, path, line, 6)
            h.see(expected, "已锁定")
            snapshot_doc = snapshot(doc_id, path, "void " + word)
            # A real Winc clean-file switch should keep the graph's click IDs.
            snapshot_doc["modified"] = word == "First"
            if snapshot_doc["modified"]:
                # Force a real guard-map change without hiding the calls in the test.
                snapshot_doc["text"] += "\n#if 0\nvoid Unused(){}\n#endif\n"
            old_root = spot(h.graph, "Run")["id"]
            point = dict(line=line, column=6)
            snapshot_doc["selections"] = [dict(start=point, end=point)]
            if colors:
                h.send("winc/documentOpened", snapshot_doc)
            h.send("winc/selectionChanged", {k:v for k,v in snapshot_doc.items() if k != "text"})
            req = h.take("winc/getEditor")
            h.send(id=req["id"], result=snapshot_doc)
            # Both the editor refresh and the later condition worker must preserve the tree.
            for stage in ("正在检查条件", "按条件过滤调用"):
                h.take("winc/render", lambda _: stage in h.screen)
                assert not any(s["tooltip"].startswith("关闭预览 · ") for s in h.graph["hotspots"])
                actual = names(h.graph)
                assert "已锁定" in h.screen and node(h, "center-file")["spans"][1]["text"] == "main.c"
                assert actual == expected, (stage, word, sorted(actual), sorted(expected))
                if word == "Write":
                    assert spot(h.graph, "Run")["id"] == old_root
                print(stage, word, sorted(actual), flush=True)

        navigate("Write", 3, board, 2, manual)
        navigate("First", 2, driver, 1, manual)
        # Jump to the inspected call site in the same file, not its definition.
        q = capture(h.user)
        press(h.plugin, h.graph, "Setup", "site")
        check(q, driver, 1, driver.read_text().index("Setup") + 1)
        h.see(manual, "已锁定")
        h.click("close-graph")
        h.see(direct, "已锁定")
        h.click("reopen-graph")
        h.see(complete, "已锁定")
        navigate("Last", 3, board, 3, complete)
        h.click("collapse-all")
        h.see(direct, "已锁定")
        navigate("Second", 2, driver, 2, direct)
        h.click("expand-all")
        h.see(complete, "已锁定")
        # The pinned center, inspected editor and next file are all different.
        # A clean-file switch must leave the original preview usable.
        press(h.plugin, h.graph, "First", "peek")
        h.see(complete, "编辑器缓冲区")
        preview("First")
        before = source_links(h.screen, "Setup")
        assert len(before) == 1
        q = capture(h.user)
        h.click(before[0])
        check(q, board, 1, 6)
        h.see(complete, "已锁定")
        other = snapshot(3, board, "Setup")
        other["modified"] = False
        if colors:
            h.send("winc/documentOpened", other)
        h.send("winc/selectionChanged", {k:v for k,v in other.items() if k != "text"})
        req = h.take("winc/getEditor")
        h.send(id=req["id"], result=other)
        for stage in ("正在检查条件", "按条件过滤调用"):
            h.see(complete, stage)
            preview("First")
            assert source_links(h.screen, "Setup") == before, "lost source links after editor switch"
        q = capture(h.user)
        h.click(source_links(h.screen, "Finish")[0])
        check(q, board, 4, 6)
        h.see(complete, "已锁定")
        preview("First")
        print("PASS: repeated preview navigation across three files with condition refresh", colors)
        print("PASS: pinned cross-file calls, delayed conditional filters, direct and full depth", colors)


if __name__ == "__main__":
    for colors in (True, False):
        with tempfile.TemporaryDirectory() as tmp:
            exercise(Path(sys.argv[1]).resolve(), Path(tmp), colors)
