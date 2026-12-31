"""Black-box structure navigation regression against the real CodeScope process."""
from pathlib import Path
import argparse, sys, tempfile
from manual_smoke import session, panel
from index_smoke import put, snapshot, at

def state_at(path, needle, occurrence=0):
    text = path.read_text(encoding="utf8")
    start = 0
    for _ in range(occurrence + 1):
        start = text.index(needle, start)
        start += 1
    pos = start - 1
    line = text[:pos].count("\n") + 1
    column = pos - text.rfind("\n", 0, pos)
    s = snapshot(1, path, needle)
    s["selections"] = [{"start": {"line": line, "column": column}, "end": {"line": line, "column": column}}]
    return s

def jump(h, state, expected):
    h.send("winc/selectionChanged", {k:v for k,v in state.items() if k != "text"})
    msg = h.plugin.get(7)
    if msg["method"] == "winc/getEditor":
        h.send(id=msg["id"], result=state)
        msg = h.plugin.get(7)
    assert msg["method"] in {"winc/render", "winc/watchSelection"}, msg
    h.action(state, full=False)
    while True:
        msg = h.plugin.get(7)
        if msg["method"] == "winc/openFile":
            got = msg["params"]
            break
        if msg["method"] == "winc/notify":
            print("notify", msg.get("params",{}).get("message", "").encode("unicode_escape").decode())
        elif msg["method"] not in {"winc/render", "winc/watchSelection"}:
            raise AssertionError(msg)
    assert got == expected, (got, expected)

parser = argparse.ArgumentParser()
parser.add_argument("--exe", type=Path, required=True)
args = parser.parse_args()

with tempfile.TemporaryDirectory() as tmp:
    base = Path(tmp)
    root = base / "project"
    header = put(root, "include/types.h", """typedef struct Inner { int value; } Inner;
typedef struct Foo { int member; Inner inner; } Foo;
extern Foo shared;
typedef struct { int value; } Left;
typedef struct { int value; } Right;
""")
    main = put(root, "src/main.c", """#include \"types.h\"
Foo global;
void run(Foo *param, Foo items[2]) {
    Foo local;
    local.member = 1;
    param->member = 2;
    items[1].member = 3;
    local.inner.value = 4;
    Left *left;
    Right *right;
    left->value = 5;
    right->value = 6;
}
void external(void) { shared.member = 7; }
""")
    htext = header.read_text(encoding="utf8")
    with session(args.exe.resolve(), base, root) as h:
        panel(h, snapshot(1, main, "run"), "")
        h.rebuild()
        jump(h, state_at(main, "local", 1), at(main, 4, 9))
        lines = htext.splitlines()
        foo_member = lines[1].index("member") + 1
        jump(h, state_at(main, "member", 0), at(header, 2, foo_member))
        jump(h, state_at(main, "member", 1), at(header, 2, foo_member))
        jump(h, state_at(main, "member", 2), at(header, 2, foo_member))
        jump(h, state_at(main, "member", 3), at(header, 2, foo_member))
        inner = lines[0].index("value") + 1
        jump(h, state_at(main, "value", 0), at(header, 1, inner))
        left_field = lines[3].index("value") + 1
        right_field = lines[4].index("value") + 1
        jump(h, state_at(main, "value", 1), at(header, 4, left_field))
        jump(h, state_at(main, "value", 2), at(header, 5, right_field))
    print("PASS struct variable, pointer, array, nested, cross-file and same-name field navigation")





