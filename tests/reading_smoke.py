"""Real stdio sessions in isolated workspaces. Does not touch the user's clipboard."""
import json
from pathlib import Path
import sys
import tempfile
from manual_smoke import session, panel
from index_smoke import put, snapshot, at
from reader_smoke import node


def show(h, key):
    h.take("winc/render", lambda _: node(h, key))
    return node(h, key)


def click(h, key, expect):
    h.click(key)
    return show(h, expect)


def edit(h, name, value):
    h.send("winc/input", dict(page="explore", id=name, value=value))


def reply(h, method, result):
    req = h.take("winc/" + method)
    h.send(id=req['id'], result=result)
    return req['params']


def read(h, path, text=None):
    req = reply(h, "readFile", {"text": path.read_text(encoding="utf8") if text is None else text})
    assert Path(req['path']) == path and req['unsaved'] is True, req


def rows(h):
    return node(h, "flow-results")["children"][0]["children"]


def prefix(h, prefix):
    def walk(items):
        for x in items:
            if x.get('id', '').startswith(prefix):
                yield x
            yield from walk(x.get('children', []))
    return list(walk(json.loads(h.screen)))


def run(exe, colors):
    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)
        root = base / "test"
        main = put(root, "main.c", "typedef struct { int limit; } Config;\nConfig cfg;\nint speed;\n"
                   "void Run(void) {\n    speed = Sample();\n    int demand = speed + cfg.limit;\n"
                   "    Apply(0, speed);\n    adjust(&speed);\n}\nvoid Tick(void){Run();}\n")
        driver = put(root, "驱动.c", "int Sample(void){ int raw=42; return raw; }\n"
                     "void Apply(int mode, int rpm){ int result=rpm; Output(result); }\nvoid Output(int v){}\n")
        put(root, "other.c", "static int speed; void Shadow(void){speed = 999;}")
        state = snapshot(1,main,"Run")
        command = [exe, "--editor-colors"] if colors else exe
        with session(command, base, root) as h:
            panel(h,state,"建立工程索引")
            h.rebuild()
            h.see({"Run","Tick","Sample","Apply","adjust"})
            click(h,"tab-analysis","flow")
            h.click("flow")
            reply(h,"getEditor",snapshot(1,main,"speed"))
            show(h, "flow-results")
            assert len(rows(h)) == 4 and "999" not in h.screen, h.screen
            assert "Sample()" in h.screen and "demand" in h.screen and "Apply(…)  ·  #2" in h.screen
            click(h,"report-candidate","flow-results")
            assert len(rows(h))==1 and "adjust" in h.screen and not prefix(h,"flow-next-")
            click(h,"report-write","flow-results")
            assert len(rows(h))==1 and "Sample" in h.screen
            old=prefix(h,"flow-next-")[0]['id']
            h.click(old)
            read(h,driver)
            show(h,"flow-results")
            assert "raw" in h.screen and "42" in h.screen and node(h,"flow-back"), h.screen
            click(h,"flow-back","flow-results")
            assert len(rows(h))==1 and "Sample" in h.screen
            click(h,"report-read","flow-results")
            assert len(rows(h))==2
            h.click(prefix(h,"flow-next-")[1]['id'])
            read(h,driver)
            show(h,"flow-results")
            assert "rpm" in h.screen and "result" in h.screen and "Apply(…)  ·  #2" in h.screen,h.screen
            h.click(old)
            click(h,"flow-back","flow-results")
            h.click(rows(h)[0]["id"])
            h.jump(at(main,6,18))
            click(h,"report-close","flow")
            # Repeated cyclic assignments remain bounded and Back re-enables tracking.
            cycle = put(root,"cycle.cpp","void test(){ int a=1; int b=a; a=b; }")
            h.click("flow")
            reply(h,"getEditor",snapshot(9,cycle,"a=1"))
            show(h,"flow-results")
            for level in range(1,9):
                click(h,"report-read","flow-results")
                only, = prefix(h,"flow-next-")
                click(h,only["id"],"flow-results")
                assert f"{level} / 8" in h.screen
            assert not prefix(h,"flow-next-")
            click(h,"flow-back","flow-results")
            assert "7 / 8" in h.screen and len(prefix(h,"flow-next-"))==1
            click(h,"report-close","flow")
            print("PASS flow: shadowing, source, use, pointer candidate, return, argument #2, stale IDs, exact jump")
            click(h,"context","context-build")
            for i in [2,3,4]:
                click(h,"context-option-"+str(i),"context-build")
            edit(h,"context-prompt","检查转速上限")
            show(h,"context-build")
            h.click("context-build")
            read(h,main,main.read_text().replace('adjust(&speed);','adjust(&speed); /* live buffer */'))
            read(h,driver)
            h.take("winc/render",lambda _:prefix(h,"context-copy-"))
            assert "live buffer" in h.screen and "检查转速上限" in h.screen
            assert "int Sample(void)" in h.screen and "void Apply" in h.screen and "void Tick" in h.screen, h.screen
            assert "int speed;" in h.screen and "Config cfg;" in h.screen, h.screen
            assert "typedef struct { int limit; } Config;" in h.screen, h.screen
            assert str(root) not in h.screen and "static int speed" not in h.screen
            stale=prefix(h,"context-copy-")[0]['id']
            click(h,"context-option-1","context-build")
            assert not prefix(h,"context-copy-")
            h.click(stale)
            h.click("context-build")
            read(h,main)
            h.take("winc/render",lambda _:prefix(h,"context-copy-"))
            assert "int Sample(void)" not in h.screen and "void Tick" in h.screen
            h.click("context-build")
            pending=h.take("winc/readFile")
            h.click("context-close")
            reset=h.take("winc/setInput")
            assert reset["params"]["id"]=="context-prompt" and reset["params"]["value"]==""
            show(h,"context")
            h.send(id=pending["id"],result={"text":main.read_text()})
            click(h,"tab-calls","relationships")
            assert not prefix(h,"context-copy-")
            print("PASS context: unsaved body, cross-file dependencies, exclusions, stale copy, late response")
            h.click("lock")
            h.click("expand-all")
            h.see({"Run","Tick","Apply","Sample","adjust","Output"})
            click(h,"tab-analysis","context")
            click(h,"context","context-build")
            click(h,"context-depth","context-build")
            h.click("context-build")
            read(h,main)
            read(h,driver)
            h.take("winc/render",lambda _:prefix(h,"context-copy-"))
            assert "void Output(int v)" in h.screen and "检查转速上限" not in h.screen
            click(h,"context-close","flow")
            click(h,"tab-calls","relationships")
            h.click("tags")
            other=snapshot(2,driver,"result=rpm") if colors else state
            reply(h,"getEditor",state)
            h.take("winc/render",lambda _: node(h,"scene-save") and not ("读取中…" in h.screen))
            h.click("scene-save")
            assert reply(h,"getEditor",other)["text"] is True
            reply(h,"showInput",{"value":"转速排查"})
            show(h,"scene-resume-0")
            assert "转速排查" in h.screen and "锁定" in h.screen
            click(h,"scene-remove-0","scene-delete-0")
            click(h,"scene-cancel","scene-resume-0")
            h.click("scene-delete-0")
            show(h,"scene-resume-0")
            click(h,"tab-calls","relationships")
            h.click("collapse-all")
            h.see({"Run","Tick","Apply","Sample","adjust"})
        settings,=list((base/"CodeScope/projects").glob("*.json"))
        stored=json.loads(settings.read_bytes())
        assert len(stored["scenes"])==1 and "检查转速上限" not in settings.read_text(encoding="utf8")
        with session(command,base,root) as h:
            # Restore while the saved cursor's file is not in the editor cache.
            start = state if colors else snapshot(2,driver,"Sample")
            panel(h,start,"已读取本地索引")
            h.click("tags")
            reply(h,"getEditor",start)
            show(h,"scenes")
            click(h,"scenes","scene-resume-0")
            h.click("scene-resume-0")
            if colors:
                assert stored["scenes"][0]["cursor"]["path"]==str(driver)
                read(h,driver)
                h.jump(at(driver,2,driver.read_text().splitlines()[1].index("result=rpm")+1))
            else:
                h.jump(at(main,4,6))
            h.see({"Run","Tick","Apply","Sample","adjust","Output"},"已锁定")
            assert "已锁定" in h.screen
            h.click("tags")
            reply(h,"getEditor",state)
            show(h,"scenes")
            click(h,"scenes","scene-resume-0")
            click(h,"scene-remove-0","scene-delete-0")
            click(h,"scene-delete-0","scene-close")
            assert not node(h,"scene-resume-0")
        legacy=json.loads(settings.read_bytes())
        assert not legacy.pop("scenes")
        legacy["bookmarks"]=[stored["scenes"][0]["center"]]
        settings.write_text(json.dumps(legacy),encoding="utf8")
        with session(command,base,root) as h:
            panel(h,state,"已读取本地索引")
            h.click("tags")
            reply(h,"getEditor",state)
            show(h,"bookmark-open-0")
            click(h,"scenes","scene-close")
            assert not node(h,"scene-resume-0")
        print("PASS session: save, confirm, cancel, restart, restore pinned graph, expand, delete; editor colors =",colors)


if __name__=="__main__":
    editions = {"lite":(False,), "colors":(True,), "both":(False,True)}
    for edition in editions[sys.argv[2] if len(sys.argv)>2 else "both"]:
        run(Path(sys.argv[1]).resolve(),edition)
