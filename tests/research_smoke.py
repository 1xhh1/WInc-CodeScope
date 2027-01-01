"""Exercise reference results with the real process and a temporary workspace."""
from pathlib import Path
import sys
import tempfile
from index_smoke import put,snapshot,at,names
from manual_smoke import session,panel
from reader_smoke import node

with tempfile.TemporaryDirectory() as tmp:
    base = Path(tmp)
    root = base/"src"
    main = put(root,"main.c","int rpm;\nvoid Run(){rpm++; Sample();}\n")
    remote = put(root,"port.c","void Sample(){rpm=3; Done();}\nvoid Done(){}")
    put(root,"shadow.c","static int rpm; void Other(){rpm=7;}")
    state = snapshot(1,main,"Run")
    with session(Path(sys.argv[1]).resolve(),base,root) as h:
        panel(h,state,"建立工程索引")
        h.rebuild()
        h.see({"Run","Sample"})
        assert node(h,"center-file")["spans"][1]["text"] == "main.c"
        h.click("collapse-all")
        h.see({"Run","Sample"})
        h.click("expand-all")
        h.see({"Run","Sample","Done"})
        h.click("graph-levels")
        h.see({"Run","Sample","Done"})
        h.click("collapse-all")
        h.see({"Run","Sample"})
        h.click("reopen-graph")
        h.see({"Run","Sample","Done"})
        h.click("graph-clear")
        h.see({"Run","Sample"})
        h.click("tab-analysis")
        h.take("winc/render",lambda _:node(h,"call-sites"))
        h.click("call-sites")
        h.take("winc/render", lambda _: node(h,"report-tree"))
        sites=node(h,"report-tree")["children"][0]["children"][0]["children"]
        target, = [item for item in sites if item.get("click")]
        assert "调用明细" in h.screen and "Sample" in h.screen
        h.click(target["id"])
        h.jump(at(main,2,main.read_text().splitlines()[1].index("Sample")+1))
        h.click("report-close")
        h.take("winc/render",lambda _:node(h,"call-sites"))
        h.click("tab-calls")
        h.see({"Run","Sample"})
        h.click("references")
        req=h.take("winc/getEditor")
        h.send(id=req["id"],result=snapshot(1,main,"rpm"))
        h.take("winc/render", lambda _: node(h,"report-tree"))
        def matches():
            groups = node(h,"report-tree")["children"][0]["children"]
            return [item for group in groups for item in group["children"] if item.get("click")]
        rows = matches()
        assert [i["children"][0]["spans"][0]["text"] for i in rows] == ["定义","读写","写入"], rows
        assert "Run()" in h.screen and "Sample()" in h.screen
        assert "main.c" in h.screen and "port.c" in h.screen
        code = rows[-1]["children"][1]["spans"]
        assert "".join(s if isinstance(s,str) else s["text"] for s in code) == "void Sample(){rpm=3; Done();}"
        h.click("report-write")
        h.take("winc/render",lambda _: node(h,"report-tree") and len(matches()) == 1)
        assert matches()[0]["id"] == rows[-1]["id"] and "main.c" not in h.screen
        h.click(matches()[0]["id"])
        h.jump(at(remote,1,15))
        h.click("report-close")
        h.take("winc/render",lambda _:h.graph)

        h.click("references")
        req = h.take("winc/getEditor")
        h.send(id=req["id"], result=snapshot(1, main, "rpm"))
        h.take("winc/render", lambda _: node(h,"report-tree"))
        h.click("report-write")
        h.take("winc/render", lambda _: node(h,"report-tree") and len(matches()) == 1)
        entry_buttons = [
            child for child in matches()[0]["children"][-1]["children"]
            if child.get("id", "").startswith("reference-entry-")
        ]
        assert entry_buttons, "variable report row should expose an entry-chain action"
        h.click(entry_buttons[0]["id"])
        h.take("winc/render", lambda _: node(h,"report-tree"))
        h.click("report-close")
        h.take("winc/render", lambda _: h.graph)
        h.click("tab-analysis")
        h.take("winc/render",lambda _:node(h,"call-path"))
        h.click("call-path")
        req=h.take("winc/showInput")
        h.send(id=req["id"],result={"value":"Done"})
        h.take("winc/render",lambda _:node(h,"report-tree"))
        assert [x["text"].split()[-1] for x in node(h,"report-tree")["items"]]==["Run","Sample","Done"]
        h.click("report-close")
        h.take("winc/render",lambda _:node(h,"entry-points"))
        h.click("entry-points")
        h.take("winc/render",lambda _:node(h,"report-tree"))
        assert "可能入口" in h.screen
        print("PASS shortest path and entry points")
        print("PASS scope, cross-file read/write and reference navigation")

    with tempfile.TemporaryDirectory() as tmp:
        callback_base = Path(tmp)
        callback_root = callback_base / "callbacks"
        callback_main = put(
            callback_root,
            "callbacks.c",
            "void on_timer(void) {}\nvoid configure(void) { register_callback(on_timer); handler = on_timer; }\n",
        )
        put(
            callback_root,
            "interfaces.c",
            "void on_open(void) {}\nvoid install(void) {\n  register_listener(\n    on_open);\n  const Ops ops = { .open = on_open };\n}\n",
        )
        state = snapshot(1, callback_main, "configure")
        with session(Path(sys.argv[1]).resolve(), callback_base, callback_root) as h:
            panel(h, state, "建立工程索引")
            h.rebuild()
            h.take("winc/render", lambda _: "configure" in h.screen)
            h.click("tab-analysis")
            h.take("winc/render",lambda _:node(h,"callbacks"))
            h.click("callbacks")
            h.take("winc/render", lambda _: node(h, "report-tree"))
            assert "on_timer" in h.screen
            assert "on_open" in h.screen
            assert "interface table" in h.screen
            assert "callback registration" in h.screen
            assert "function pointer assignment" in h.screen
            print("PASS project-wide callback registration and function-pointer candidates")

    code = "void Switch(){\n#if BOARD==1\n Fast();\n#else\n Slow();\n#endif\n}\n"
    main = put(root,"main.c",code)
    src = put(root,"caller.c","void Caller(){\n#if BOARD==2\nSwitch();\n#endif\n}")
    with session(Path(sys.argv[1]).resolve(),base,root) as h:
        panel(h,snapshot(1,main,"Switch"),"已读取本地索引")
        h.rebuild()
        h.see({"Switch","Fast","Slow","Caller"})
        def flags(value):
            h.click("defines")
            req=h.take("winc/showInput")
            h.send(id=req["id"],result={"value":value})
            h.take("winc/render",lambda _:value in h.screen)
        flags("BOARD=1")
        h.click("profile-link")
        h.see({"Switch","Fast"})
        h.click("profile-b")
        h.see({"Switch","Fast","Slow","Caller"},"不确定分支")
        flags("BOARD=2")
        h.see({"Switch","Slow","Caller"})
        h.click("profile-c")
        h.see({"Switch","Fast","Slow","Caller"},"不确定分支")
        flags("BOARD=3")
        h.see({"Switch","Slow"})
        h.click("profile-a")
        h.see({"Switch","Fast"})
        print("PASS three profiles, unknown guards, incoming and outgoing call filtering")

        state = snapshot(1, main, "Switch")
        state["selections"] = [dict(start=dict(line=3, column=3), end=dict(line=3, column=3))]
        h.click("tags")
        req = h.take("winc/getEditor")
        assert req["params"] == {"text": False}
        h.send(id=req["id"], result=state)
        h.take("winc/render", lambda _: node(h,"bookmarks-panel") and "Fast" in h.screen and "L3:3" in h.screen)
        saved_note = "check fast branch " + "故障状态" * 200
        h.send("winc/input", dict(page="explore", id="bookmark-note", value=saved_note))
        h.click("bookmark-save")
        req = h.take("winc/getEditor")
        assert req["params"] == {"text": False}
        h.send(id=req["id"], result=state)
        h.take("winc/render", lambda _: node(h,"bookmark-open-0") and "check fast branch" in h.screen)
        h.send("winc/input", dict(page="explore", id="bookmark-search", value="no-such-bookmark"))
        h.take("winc/render", lambda _: not node(h,"bookmark-open-0") and "没有匹配" in h.screen)
        h.send("winc/input", dict(page="explore", id="bookmark-search", value="fast branch"))
        h.take("winc/render", lambda _: node(h,"bookmark-open-0") and "main.c" in h.screen)
        h.click("bookmark-noted")
        h.take("winc/render", lambda _: node(h,"bookmark-open-0") and "1 / 1" in h.screen)
        h.send("winc/key",dict(page="explore",id="bookmark-search",key="escape"))
        assert h.take("winc/setInput")["params"] == dict(page="explore",id="bookmark-search",value="")
        h.take("winc/render", lambda _: node(h,"bookmark-group-0") and not node(h,"bookmark-filter-clear"))
        h.click("bookmark-group-0")
        h.take("winc/render", lambda _: not node(h,"bookmark-open-0"))
        h.click("bookmark-fold-0")
        h.take("winc/render", lambda _: node(h,"bookmark-open-0"))
        h.click("bookmark-export")
        write = h.take("winc/writeFile")
        assert write["params"]["path"].endswith(".codescope-bookmarks.json")
        exported = write["params"]["text"]
        assert "check fast branch" in exported and "Fast" in exported
        h.take("winc/notify")
        h.take("winc/render")
        h.send(id=write["id"], result={})
        h.take("winc/notify")
        h.take("winc/render")
        h.click("bookmark-import")
        choose = h.take("winc/chooseFile")
        assert "json" in choose["params"]["extensions"]
        h.send(id=choose["id"], result={"paths": [str(root / "import.json")]})
        read = h.take("winc/readFile")
        h.send(id=read["id"], result={"text": exported})
        h.take("winc/notify")
        h.take("winc/render", lambda _: node(h,"bookmark-open-0"))
        h.click("tab-calls")
        h.take("winc/render", lambda _: h.graph is not None)
        h.click("graph-options")
        h.take("winc/render", lambda _: node(h,"graph-file"))
        h.click("graph-file")
        h.take("winc/render",lambda _: not node(h,"center-file"))
    put(root,"main.c","\n\n"+code)
    with session(Path(sys.argv[1]).resolve(),base,root) as h:
        state = snapshot(1, main, "Switch")
        panel(h,state,"已读取本地索引")
        h.click("tags")
        req = h.take("winc/getEditor")
        h.send(id=req["id"], result=state)
        h.take("winc/render", lambda _: node(h,"bookmark-open-0") and "check fast branch" in h.screen)
        assert not node(h,"center-file")
        h.click("tab-calls")
        h.take("winc/render", lambda _: h.graph is not None)
        h.click("graph-options")
        h.take("winc/render", lambda _: node(h,"graph-file"))
        h.click("graph-file")
        h.take("winc/render",lambda _:node(h,"center-file"))
        assert "BOARD=1" in h.screen and "Fast" in h.screen and "Switch" in h.screen
        h.click("tags")
        req = h.take("winc/getEditor")
        h.send(id=req["id"], result=state)
        h.take("winc/render", lambda _: node(h,"bookmark-open-0"))
        h.click("bookmark-open-0")
        assert h.take("winc/setInput")["params"] == dict(page="explore",id="bookmark-note",value=saved_note)
        h.jump(at(main,5,2))
        h.take("winc/render", lambda _: node(h,"bookmark-open-0")["selected"])
        h.click("bookmark-edit-0")
        h.take("winc/render", lambda _: node(h,"bookmark-edit-text"))
        h.send("winc/input", dict(page="explore", id="bookmark-edit-text", value="discard me"))
        h.send("winc/key", dict(page="explore",id="bookmark-edit-text",key="escape"))
        h.take("winc/render", lambda _: not node(h,"bookmark-edit-text") and "discard me" not in h.screen)
        h.click("bookmark-edit-0")
        h.take("winc/render", lambda _: node(h,"bookmark-edit-text"))
        h.send("winc/input", dict(page="explore", id="bookmark-edit-text", value="updated after restart"))
        h.click("bookmark-edit-save")
        assert h.take("winc/setInput")["params"]["value"] == "updated after restart"
        h.take("winc/render", lambda _: "updated after restart" in h.screen and not node(h,"bookmark-edit-text"))
        h.click("clear-bookmarks")
        h.take("winc/render", lambda _: node(h,"bookmark-clear-confirm") and node(h,"bookmark-open-0"))
        h.click("bookmark-clear-cancel")
        h.take("winc/render", lambda _: not node(h,"bookmark-clear-confirm") and node(h,"bookmark-open-0"))
        h.click("bookmark-delete-0")
        assert h.take("winc/setInput")["params"]["value"] == ""
        h.take("winc/render", lambda _: not node(h,"bookmark-open-0"))
        h.click("tags")
        h.take("winc/render", lambda _: not node(h,"bookmarks-panel"))
        print("PASS cursor bookmarks, notes, search, export/import, exact jumps and restart persistence")

    with tempfile.TemporaryDirectory() as tmp:
        autosar_base = Path(tmp)
        autosar_root = autosar_base / "autosar"
        put(
            autosar_root,
            "include/SchM_Can.h",
            "# define SchM_Enter_Can_CAN_EXCLUSIVE_AREA_1() SuspendAllInterrupts()\n",
        )
        wrapped = put(
            autosar_root,
            "app/motor.c",
            "#define APP_FUNC(ret, code) ret\n"
            "#define RUNNABLE(name) void name(void)\n"
            "APP_FUNC(void, OS_CODE) SuspendAllInterrupts(void)\n{\n    PAL_DisableInterrupts();\n}\n"
            "RUNNABLE(RunTenMs) { SchM_Enter_Can_CAN_EXCLUSIVE_AREA_1();\n    SuspendAllInterrupts(); }\n"
            "void PAL_DisableInterrupts(void) {}\n",
        )
        put(
            autosar_root,
            "app/caller.c",
            "void RunRemote(void) { SchM_Enter_Can_CAN_EXCLUSIVE_AREA_1(); }\n",
        )
        with session(Path(sys.argv[1]).resolve(), autosar_base, autosar_root) as h:
            panel(h, snapshot(1, wrapped, "SuspendAllInterrupts"), "建立工程索引")
            h.scope("include;app")
            h.rebuild()
            h.see({"SuspendAllInterrupts", "RunTenMs", "RunRemote", "PAL_DisableInterrupts"})
            assert any(
                "via" in (s.get("tooltip") or "") and "SchM_Enter" in (s.get("tooltip") or "")
                and "SuspendAllInterrupts" in (s.get("tooltip") or "")
                for s in h.graph["hotspots"]
            )
            assert "可运行实体" in h.screen
        with session(Path(sys.argv[1]).resolve(), autosar_base, autosar_root) as h:
            panel(h, snapshot(1, wrapped, "SuspendAllInterrupts"), "已读取本地索引")
            assert names(h.graph) == {"SuspendAllInterrupts", "RunTenMs", "RunRemote", "PAL_DisableInterrupts"}
            assert "可运行实体" in h.screen
        with session(Path(sys.argv[1]).resolve(), autosar_base, autosar_root) as h:
            panel(h, snapshot(1, wrapped, "RunTenMs"), "已读取本地索引")
            h.click("tab-analysis")
            h.take("winc/render", lambda _: node(h, "call-sites"))
            h.click("call-sites")
            h.take("winc/render", lambda _: node(h, "report-tree"))
            items = node(h, "report-tree")["children"][0]["children"][0]["children"]
            calls = [row for row in items if row.get("click") and
                     "SuspendAllInterrupts" in row["children"][0]["spans"][1]["text"]]
            assert len(calls) == 2, calls
            macro, direct = [row["children"] for row in calls]
            assert "SchM_Enter" in macro[2]["tooltip"] and "SuspendAllInterrupts" in macro[2]["tooltip"]
            assert len(direct) == 2 and "部分位置或源码不可用" not in h.screen
            h.click(macro[0]["spans"][1]["link"])
            h.jump(at(wrapped, 3, wrapped.read_text().splitlines()[2].index("SuspendAllInterrupts") + 1))
            h.click(calls[0]["id"])
            h.jump(at(wrapped, 7, wrapped.read_text().splitlines()[6].index("SchM_Enter") + 1))
        print("PASS AUTOSAR mixed direct/macro call-site evidence, invocation and definition navigation")

    with tempfile.TemporaryDirectory() as tmp:
        graph_base = Path(tmp)
        graph_root = graph_base / "graph"
        main = put(
            graph_root,
            "app/main.c",
            "void Run(void) { AppWork(); DeepWork(); Rte_Generated(); }\n",
        )
        put(graph_root, "app/app.c", "void AppWork(void) { AppHelper(); }\nvoid AppHelper(void) {}\n")
        put(graph_root, "lib/deep.c", "void DeepWork(void) { DeepHelper(); }\nvoid DeepHelper(void) {}\n")
        put(graph_root, "gen/Rte_Generated.c", "void Rte_Generated(void) { GenHelper(); }\nvoid GenHelper(void) {}\n")
        with session(Path(sys.argv[1]).resolve(), graph_base, graph_root) as h:
            panel(h, snapshot(1, main, "Run"), "建立工程索引")
            h.scope("app;lib;gen")
            h.rebuild()
            h.see({"Run", "AppWork", "DeepWork", "Rte_Generated"})
            h.click("graph-options")
            h.take("winc/render", lambda _: node(h, "graph-filter-files"))
            h.send("winc/input", dict(page="explore", id="graph-filter-files", value="app.c"))
            h.click("graph-apply")
            h.take("winc/render", lambda _: h.graph and names(h.graph) == {"Run", "AppWork"})
            h.send("winc/input", dict(page="explore", id="graph-filter-files", value=""))
            h.click("graph-apply")
            h.take("winc/render", lambda _: h.graph and names(h.graph) == {"Run", "AppWork", "DeepWork", "Rte_Generated"})
            h.click("graph-generated")
            h.take("winc/render", lambda _: h.graph and names(h.graph) == {"Run", "AppWork", "DeepWork"})
            h.click("graph-depth")
            h.take("winc/render", lambda _: "深度：1 层" in h.screen)
            h.click("expand-all")
            h.take("winc/render", lambda _: h.graph and "DeepHelper" not in h.screen and "AppHelper" not in h.screen)
            h.click("graph-export-mermaid")
            write = h.take("winc/writeFile")
            assert write["params"]["path"].endswith(".codescope-callgraph.mmd")
            assert "flowchart LR" in write["params"]["text"]
            h.take("winc/notify")
            h.send(id=write["id"], result={})
            h.take("winc/notify")
            h.take("winc/render")
        print("PASS graph file/generated/depth filters and Mermaid export")

    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)
        root = base/"nav"
        header = put(root, "include/motor.h",
                     "typedef struct Motor { int value; int count; } Motor;\nextern int g_speed;\n")
        main = put(root, "app/main.c",
                   "void Run(void){ Motor motor; motor.value = g_speed; }\nint g_speed = 0;\n")
        head_text = header.read_text(encoding="utf8")
        with session(Path(sys.argv[1]).resolve(), base, root) as h:
            panel(h, snapshot(1, main, "value"), "建立工程索引")
            h.rebuild()
            h.take("winc/render", lambda _: "工程索引完成" in h.screen)
            h.action(snapshot(1, main, "value"))
            h.jump(at(header, 1, head_text.index("value") + 1))
            h.action(snapshot(1, main, "g_speed"))
            h.jump(at(main, 2, 5))
            h.action(snapshot(1, main, "Motor"))
            h.jump(at(header, 1, head_text.rindex("Motor") + 1))
        print("PASS global variable, struct type and member jumps")
