"""Exercise reference results with the real process and a temporary workspace."""
from pathlib import Path
import sys
import tempfile
from index_smoke import put,snapshot,at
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
        h.take("winc/render",lambda _: h.graph and len([s for s in h.graph["hotspots"] if s["id"].startswith("go-")]) == 1)
        h.click("expand-all")
        h.see({"Run","Sample"})
        h.click("graph-levels")
        h.see({"Run","Sample","Done"})
        h.click("collapse-all")
        h.take("winc/render",lambda _:h.graph and any(s["id"] == "reopen-graph" for s in h.graph["hotspots"]))
        h.click("reopen-graph")
        h.see({"Run","Sample","Done"})
        h.click("graph-clear")
        h.see({"Run","Sample"})
        h.click("call-sites")
        h.take("winc/render", lambda _: node(h,"report-tree"))
        sites=node(h,"report-tree")["children"][0]["children"][0]["children"]
        target, = [item for item in sites if item.get("click")]
        assert "调用明细" in h.screen and "Sample" in h.screen
        h.click(target["id"])
        h.jump(at(main,2,main.read_text().splitlines()[1].index("Sample")+1))
        h.click("report-close")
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
        h.click("graph-options")
        h.take("winc/render",lambda _:node(h,"call-path"))
        h.click("call-path")
        req=h.take("winc/showInput")
        h.send(id=req["id"],result={"value":"Done"})
        h.take("winc/render",lambda _:node(h,"report-tree"))
        assert [x["text"].split()[-1] for x in node(h,"report-tree")["items"]]==["Run","Sample","Done"]
        h.click("report-close")
        h.take("winc/render",lambda _:h.graph)
        h.click("entry-points")
        h.take("winc/render",lambda _:node(h,"report-tree"))
        assert "可能入口" in h.screen
        print("PASS shortest path and entry points")
        print("PASS scope, cross-file read/write and reference navigation")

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

        h.click("history")
        h.take("winc/render",lambda _:node(h,"bookmark"))
        h.click("bookmark")
        h.take("winc/render",lambda _:node(h,"bookmarks"))
        h.click("graph-file")
        h.take("winc/render",lambda _: not node(h,"center-file"))
    put(root,"main.c","\n\n"+code)
    with session(Path(sys.argv[1]).resolve(),base,root) as h:
        panel(h,snapshot(1,main,"Switch"),"已读取本地索引")
        h.click("history")
        h.take("winc/render",lambda _:node(h,"bookmarks"))
        assert not node(h,"center-file")
        h.click("graph-file")
        h.take("winc/render",lambda _:node(h,"center-file"))
        assert "BOARD=1" in h.screen and "Run" in h.screen and "Switch" in h.screen
        h.send("winc/click",dict(page="explore",id="bookmarks",item="0"))
        h.jump(at(main,3,6))
        h.click("bookmark")
        h.take("winc/render",lambda _:not node(h,"bookmarks"))
        print("PASS bookmarks, saved flags and reading history across restart")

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
