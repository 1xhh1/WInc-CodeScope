"""Exercise English and Chinese payloads, macros and optional colors with a private host."""
import argparse
from contextlib import contextmanager
import json
import os
from pathlib import Path
import re
import shutil
import tempfile
import uuid
from index_smoke import Peer, Harness, ROOT, put, snapshot, spot
from manual_smoke import quiet, idle
from compat_smoke import capture, check

def links(h,prefix):
    return re.findall('"id": "('+prefix+'-[0-9]+-[0-9]+)"',h.screen)

@contextmanager
def host(base,root,exe,tint=False,locale="en-US"):
    user="codescope-macro-"+uuid.uuid4().hex
    peer=Peer([exe,"--editor-colors"] if tint else exe,ROOT,
              env=dict(os.environ,LOCALAPPDATA=str(base),USERNAME=user))
    try:
        h=Harness(peer)
        h.user=user
        h.send("winc/initialize",dict(protocol=1,locale=locale,version="0.4.0",workspace=dict(path=str(root))))
        yield h
        h.send("winc/exit")
        assert peer.proc.wait(5)==0
    finally:
        peer.close()

def start(h,state,label):
    h.send("winc/pageOpened",dict(page="explore",width=340))
    h.authorize()
    h.send("winc/selectionChanged",{k:v for k,v in state.items() if k!="text"})
    h.take("winc/watchSelection",lambda m:not m["params"]["enabled"])
    req=h.take("winc/getEditor")
    h.send(id=req["id"],result=state)
    h.take("winc/render",lambda _:h.graph and label in h.screen)

def flags(h,options):
    h.click("defines")
    req=h.take("winc/showInput")
    assert "Build flags" in req["params"]["title"]
    h.send(id=req["id"],result={"value":options})
    h.take("winc/render",lambda _:options in h.screen and "branches-view" in h.screen)

def verify(h,action,path,line,col):
    q=capture(h.user)
    action()
    check(q,path,line,col)
    h.take("winc/render")

def exercise_tutorial(exe,base,editor):
    root = base / "macros"
    if root.exists():
        shutil.rmtree(root)
    shutil.copytree(ROOT / "demo/macros", root)
    src = root / "app/check.c"
    state = snapshot(1, src, "STATUS")
    with host(base, root, exe, editor) as h:
        start(h, state, "Build index")
        h.scope("app;include")
        h.click("reindex")
        h.take("winc/render", lambda _: "Index ready" in h.screen and "Expansion preview" in h.screen)
        assert "limits_demo.h:3" in h.screen and "((t + 1) > 87U)" in h.screen
        h.click("maximize-details")
        h.take("winc/render", lambda _: "Restore split view" in h.screen and not h.graph)
        assert "Expansion preview" in h.screen and "Follow cursor" in h.screen
        for word, expected in [("JOIN", "read_input"), ("LABEL", r'\"input\"'), ("STATUS", "87U")]:
            h.click("refresh")
            h.take("winc/watchSelection", lambda m: m["params"]["enabled"])
            current = snapshot(1, src, word)
            h.send("winc/selectionChanged", {k:v for k,v in current.items() if k!="text"})
            h.take("winc/render", lambda _: "Expansion preview" in h.screen and expected in h.screen)
            assert not h.graph
        for option, yes, no in [("BOARD=2", "✓", "−"), ("BOARD=1", "−", "✓"),
                                ("-UBOARD", "−", "✓"), ("", "?", "?")]:
            flags(h, option)
            assert f"{yes}     return STATUS" in h.screen and f"{no}     return 0;" in h.screen
            assert not h.graph
        h.click("maximize-details")
        h.take("winc/render", lambda _: h.graph and "Expansion preview" in h.screen)
    print("PASS: tutorial macros, details-only refresh, four branch configurations")

def exercise(exe,base,editor):
    if (exe.parent/'plugin.json').is_file():
        manifest=json.loads((exe.parent/'plugin.json').read_text(encoding='utf8'))
        cmd=manifest['main']['command']['windows']
        permission,=(p for p in manifest['permissions'] if p['kind']=='process')
        args=['--editor-colors'] if editor else []
        assert permission.get('args',[])==args
        assert cmd==' '.join([permission['command'],*args])
        assert manifest['main'].get('documents',[])==(['c','cpp'] if editor else [])
        ui = manifest['contributes']
        tab, = [b for b in ui['buttons'] if b['where'] == 'tabBar']
        assert tab['icon'] == 'icons/codescope.svg' and tab['title'] == '%command.panelTooltip%'
        assert any(p['icon'] == tab['icon'] and p['where'] == 'panel' for p in ui['pages'])
        assert (exe.parent/tab['icon']).is_file()
        panel, = [m for m in ui['menus'] if m['command'] == tab['command']]
        assert set(panel['where']) == {'editor', 'selection'} and panel['icon'] == 'winc:layers'
        assert not any(m['command'].endswith(('.collapse-all', '.expand-all')) for m in ui['menus'])
        if not (exe.parent / "CHANGELOG.md").is_file():
            raise AssertionError("CHANGELOG.md must be packaged for Winc update notes")
        assert (exe.parent / "CHANGELOG.md").read_text(encoding="utf8").find("## 1.8.0") >= 0
        keys = {k['key']: k['command'] for k in ui['keybindings']}
        assert keys['ctrl+alt+g'] == keys['ctrl+f9'] == tab['command']
        assert keys['ctrl+alt+d'] == 'main:lh.codescope.definition'
        assert keys['ctrl+alt+l'] == 'main:lh.codescope.lock'
        assert keys['ctrl+alt+b'] == 'main:lh.codescope.bookmark'
        assert (exe.parent/'icons'/'bookmark.svg').is_file()
        for tag in ('en-US','zh-CN'):
            strings=json.loads((exe.parent/'locales'/f'{tag}.json').read_text(encoding='utf8'))
            expected = 'CodeScope · ' + ('Toggle Panel' if tag == 'en-US' else '切换面板')
            assert strings['command.panel'] == expected
            tip = strings['command.panelTooltip']
            assert tip.startswith(expected) and 'Ctrl+Alt+G' in tip and 'Ctrl+F9' in tip
            for key in ('plugin.name','plugin.description','command.definition','command.panel','command.panelTooltip'):
                assert strings[key] and ('%'+key+'%') in json.dumps(manifest)
                if tag=='en-US':
                    assert not re.search('[一-鿿]',strings[key])
    root=base/'workspace'
    header=put(root,'include/Motor.h', '#define LIMIT 87U\n#define IS_HOT(x) ((x) > LIMIT)\n#define STATUS(n) \\\n    IS_HOT(n)\n#define FUNC(r,c) r\n')
    src=put(root,'app/main.c','#include "Motor.h"\nFUNC(int, CODE) Read(int t){\n#if defined(BOARD) && BOARD == 2\n return STATUS(t + 1);\n#else\n return 0;\n#endif\n}\n')
    state=snapshot(1,src,"STATUS")
    with host(base,root,exe,editor) as h:
        if editor:
            # On Windows the loader can still be doing cold-start I/O after
            # Popen returns. Separate initialization from the document event.
            # Fail on any unsolicited traffic throughout both intervals.
            quiet(h, 1.5)
            assert not (base/"workspace.codescope").exists()
            h.send("winc/documentOpened",state)
            idle(h)
        start(h,state,"Build index")
        assert not re.search("[一-鿿]",h.screen),h.screen[:240]
        assert not (base/"workspace.codescope").exists()
        h.click("reindex")
        h.take("winc/render",lambda _:h.graph and "Index ready" in h.screen and "Expansion preview" in h.screen)
        assert not re.search("[一-鿿]",h.screen)
        assert "((t + 1) > 87U)" in h.screen and "#define STATUS(n)" in h.screen
        assert "Motor.h:3" in h.screen and "Callers" in h.screen and "Callees" in h.screen
        assert "#define" in spot(h.graph,"STATUS")["tooltip"]
        link,=links(h,"macrodef")
        verify(h,lambda:h.click(link),header,3,9)
        verify(h,lambda:h.click(spot(h.graph,"STATUS")["id"]),header,3,9)
        verify(h,lambda:h.action(state),header,3,9)
        verify(h,lambda:h.action(snapshot(1,src,"FUNC")),header,5,9)
        h.click("branches")
        h.take("winc/render",lambda _:"branches-view" in h.screen)
        assert "?  return STATUS" in h.screen
        h.click(link)
        quiet(h,.2)
        flags(h,"-DBOARD=2")
        assert "✓  return STATUS" in h.screen and "−  return 0;" in h.screen
        verify(h,lambda:h.click(links(h,'branchline')[1]),src,4,1)
        if editor:
            h.click("tint")
            assert h.take("winc/setColors")["params"]==dict(document=1,revision=1,kinds=["comment"],data=[6,1,10,0])
            h.take("winc/render",lambda _:"Clear tint" in h.screen)
            # Moving in the same revision must not trigger a second color upload.
            h.click("live")
            h.take("winc/watchSelection",lambda m:m["params"]["enabled"])
            h.take("winc/render",lambda _:"Stop following" in h.screen)
            other=snapshot(1,src,"return 0")
            h.send("winc/selectionChanged",{k:v for k,v in other.items() if k!="text"})
            h.take("winc/render",lambda _:"Clear tint" in h.screen and "Expansion preview" not in h.screen)
            quiet(h,.2)
            h.click("live")
            h.take("winc/watchSelection",lambda m:not m["params"]["enabled"])
            h.take("winc/render",lambda _:"Follow cursor" in h.screen)
            h.send("winc/documentChanged",dict(document=1,revision=2,baseRevision=1,text=""))
            colors=h.take("winc/setColors")["params"]
            assert colors["revision"]==2 and not colors["data"]
            idle(h)
            revised=snapshot(1,src,"STATUS",2)
            h.click("refresh")
            h.take("winc/watchSelection",lambda m:m["params"]["enabled"])
            h.send("winc/selectionChanged",{k:v for k,v in revised.items() if k!="text"})
            h.send(id=h.take("winc/getEditor")["id"],result=revised)
            assert h.take("winc/setColors")["params"]["data"]==[6,1,10,0]
            h.take("winc/render",lambda _:"Clear tint" in h.screen)
            h.send("winc/pageClosed",{"page":"explore"})
            assert not h.take("winc/setColors")["params"]["data"]
            h.take("winc/watchSelection",lambda m:not m["params"]["enabled"])
            quiet(h)
        else:
            assert "Dim code" not in h.screen
            flags(h,"-UBOARD")
            assert "−  return STATUS" in h.screen and "✓  return 0;" in h.screen
            h.click("help")
            h.take("winc/render",lambda _:"Hide help" in h.screen)
            assert not re.search("[一-鿿]",h.screen)
            h.click("layout")
            h.take("winc/render",lambda _:'"id": "calls"' in h.screen)
            assert not re.search("[一-鿿]",h.screen)
    cache=base/'workspace.codescope'/'index.json'
    raw=cache.read_bytes()
    assert b"87U" not in raw and b"return STATUS" not in raw and b"BOARD=2" not in raw
    with host(base,root,exe,editor,locale="zh-CN")as h:
        start(h,state,"已读取本地索引")
        assert "展开预览" in h.screen and "87U" in h.screen
        assert cache.read_bytes()==raw
    with host(base,root,exe,editor,locale="en-GB")as h:
        start(h,state,"Index loaded")
        assert "Expansion preview" in h.screen and "87U" in h.screen
        put(root,'include/B.h','#define STATUS(n) ((n) < 9)\n')
        h.click("reindex")
        h.take("winc/render",lambda _:len(links(h,'macroview'))==2)
        assert "Expansion preview" not in h.screen
        h.click(links(h,"macroview")[0])
        h.take("winc/render",lambda _:"Expansion preview" in h.screen)
        assert "((t + 1) < 9)" in h.screen
        h.action(state)
        h.take("winc/render", lambda _: '"id": "candidate-tree"' in h.screen)
        assert "Choose a definition" in h.screen and h.screen.count('"detail"') >= 2
        h.click("candidate-close")
        h.take("winc/render", lambda _: '"id": "candidate-tree"' not in h.screen)
        h.send("winc/workspaceChanged",{"path":str(base/"empty")})
        h.take("winc/render",lambda _:"Workspace changed" in h.screen)
        assert 'Motor.h' not in h.screen and 'BOARD=2' not in h.screen
    legacy=json.loads(raw)
    del legacy["macros"]
    legacy["format"]=1
    cache.write_text(json.dumps(legacy),encoding='utf8')
    with host(base,root,exe,editor,locale="de-DE") as h:
        start(h,state,"Index loaded")
        assert "Rebuild once" in h.screen and not links(h,"macrodef")
    print("PASS: English, Chinese, macro graph, cursor, Ctrl+Alt+D, nested expansion, branches, ambiguity, reload, legacy index, editor colors =",editor)

if __name__=='__main__':
    parser=argparse.ArgumentParser()
    parser.add_argument("--exe",type=Path,required=True)
    parser.add_argument("--editor",action="store_true")
    args=parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        exercise_tutorial(args.exe.resolve(), Path(tmp).resolve()/"tutorial", args.editor)
        exercise(args.exe.resolve(),Path(tmp).resolve(),args.editor)
