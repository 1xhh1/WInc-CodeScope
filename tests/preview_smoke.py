"""Real-process smoke test for full function and macro eye previews."""
import argparse
import json
import sys
import tempfile
from pathlib import Path

from index_smoke import at, press, put, snapshot
from manual_smoke import panel, session
from macro_smoke import host, start


def all_nodes(nodes):
    for node in nodes:
        yield node
        yield from all_nodes(node.get("children", []))


def find_id(nodes, key):
    return next((node for node in all_nodes(nodes) if node.get("id") == key), None)


def preview_rows(screen):
    nodes = json.loads(screen)
    box = next(
        node
        for node in all_nodes(nodes)
        if str(node.get("id", "")).startswith("preview-lines-")
    )
    rows = []
    for row in box["children"]:
        spans = row["children"][0]["spans"]
        rows.append(
            "".join(span if isinstance(span, str) else span.get("text", "") for span in spans)
        )
    return rows


def wait_preview(h, name, marker=None):
    h.take(
        "winc/render",
        lambda _: find_id(json.loads(h.screen), "preview-symbol") is not None
        and find_id(json.loads(h.screen), "preview-symbol")["text"] == name
        and (marker is None or marker in h.screen),
    )


def exercise(exe, base):
    root = base / "proj"
    body = "".join(f"    int v{i} = {i};\n" for i in range(20))
    main_text = (
        "#define LIMIT 87U\n"
        "#if defined(BOARD)\n"
        "#define STATUS(n) \\\n"
        "    ((n) > LIMIT)\n"
        "#endif\n"
        "#define OTHER 1\n"
        "void Sink(void) {}\n"
        "void LongEntry(void)\n"
        "{\n"
        + body
        + "    STATUS(v1 + v2);\n"
        "    Sink();\n"
        "    HiddenTarget();\n"
        "}\n"
    )
    util_text = (
        "void HiddenTarget(void)\n"
        "{\n"
        + "".join(f"    int w{i} = {i};\n" for i in range(24))
        + "}\n"
        "void ExtraAfter(void)\n"
        "{\n"
        "    int tail = 1;\n"
        "}\n"
    )
    util_lines = util_text.splitlines()
    target_end = next(
        i
        for i, line in enumerate(util_lines, 1)
        if i > 2 and line == "}" and util_lines[i - 2].startswith("    int w")
    )
    extra_first = next(i for i, line in enumerate(util_lines, 1) if "ExtraAfter" in line)
    assert target_end + 1 == extra_first
    main = put(root, "main.c", main_text)
    util = put(root, "util.c", util_text)
    main_lines = main_text.splitlines()
    long_line = next(i for i, line in enumerate(main_lines, 1) if "LongEntry" in line)
    long_end = len(main_lines)
    with host(base, root, exe, False, "en-US") as h:
        start(h, snapshot(1, main, "LongEntry"), "Build index")
        h.click("reindex")
        h.take(
            "winc/render",
            lambda _: h.graph is not None and "Index ready" in h.screen,
        )
        press(h.plugin, h.graph, "LongEntry", "peek")
        wait_preview(h, "LongEntry")
        rows = preview_rows(h.screen)
        start_line = max(1, long_line - 2)
        assert len(rows) == long_end - start_line + 1, (len(rows), long_end, start_line)
        assert rows[-1].rstrip().endswith("}"), rows[-1]
        assert any("STATUS(v1 + v2);" in row for row in rows)
        assert f"L{start_line}–{long_end}" in h.screen

        press(h.plugin, h.graph, "STATUS", "peek")
        wait_preview(h, "STATUS")
        rows = preview_rows(h.screen)
        assert len(rows) == 4, rows
        joined = "\n".join(rows)
        assert "#if defined(BOARD)" in joined, joined
        assert "#define STATUS(n) \\" in joined, joined
        assert "((n) > LIMIT)" in joined, joined
        assert "#endif" in joined, joined
        assert "OTHER" not in joined and "LIMIT 87U" not in joined, joined
        assert "L2–5" in h.screen

        for label, reply in (
            ("LF", util_text),
            ("CRLF", util_text.replace("\n", "\r\n")),
        ):
            press(h.plugin, h.graph, "HiddenTarget", "peek")
            request = h.take("winc/readFile")
            assert Path(request["params"]["path"]) == util
            h.send(id=request["id"], result={"text": reply})
            wait_preview(h, "HiddenTarget", "Workspace file")
            rows = preview_rows(h.screen)
            assert len(rows) == target_end, (label, len(rows), target_end)
            assert rows[-1].rstrip().endswith("}"), (label, rows[-1])
            assert any("int w23 = 23;" in row for row in rows), label
            assert not any("ExtraAfter" in row or "tail" in row for row in rows), label
            assert f"L1–{target_end}" in h.screen, (label, h.screen[:400])
            press(h.plugin, h.graph, "HiddenTarget", "peek")
    print("PASS: full function and macro previews in editor and workspace files")


def source_links(screen, word):
    return [
        span["link"]
        for node in all_nodes(json.loads(screen)) if node.get("mono")
        for span in node.get("spans", []) if isinstance(span, dict)
        and span.get("text") == word and span.get("link", "").startswith("src-")
    ]


def exercise_links(exe, base):
    root = base / "links"
    # The current editor and the readFile snapshot have independent edits.
    # Both must win over disk even if they contain the same local name.
    main = put(root, "app.c", "void Start(void) { Inspect(); }\nvoid Commit(void) {}\n")
    main_text = "void Start(void) { int cfg = 0; Inspect(); }\n\nvoid Commit(void) {}\n"
    types = put(root, "types.h",
                "typedef struct { int level; } Settings;\n"
                "typedef struct { int level; } Other;\n"
                "void Send(int value);\n#define DEFAULT_MODE 7\n")
    file = put(root, "采集.cpp", "void Inspect(void) { Commit(); }\nvoid Local(void) {}\n")
    first = put(root, "one.c", "void Duplicate(void) {}\n")
    second = put(root, "two.c", "\nvoid Duplicate(void) {}\n")
    source = (
        "void Inspect(Settings *p) {\r\n"
        "\tSettings cfg;\r\n"
        "\t/*测🚀*/memset((void *)&cfg, 0, sizeof(cfg));\r\n"
        "\tcfg.level = p->level + DEFAULT_MODE;\r\n"
        "\tCommit(); Local(); Send(0); Duplicate();\r\n"
        "\tconst char *s = \"cfg\"; // cfg\r\n"
        "}\r\n"
        "void Local(void) {}\r\n"
    )
    with session(exe, base, root) as h:
        panel(h, snapshot(1, main, "Start", text=main_text), "")
        h.rebuild()
        h.take("winc/render", lambda _: h.graph and "工程索引完成" in h.screen)
        h.click("lock")
        h.take("winc/render", lambda _: "已锁定" in h.screen)
        press(h.plugin, h.graph, "Inspect", "peek")
        req = h.take("winc/readFile")
        assert req["params"] == {"path": str(file), "unsaved": True}
        h.send(id=req["id"], result={"text": "\ufeff" + source})
        wait_preview(h, "Inspect", "工作区文件")
        def links(word):
            return source_links(h.screen, word)

        assert len(set(links("cfg"))) == 4
        assert not any(links(w) for w in ["void", "sizeof", "0", "->", "const"])
        for word, i, location in [
            ("cfg", 1, at(file, 2, 11)), ("cfg", 2, at(file, 2, 11)),
            ("p", 1, at(file, 1, 24)),
            ("level", 0, at(types, 1, 22)), ("level", 1, at(types, 1, 22)),
            ("Commit", 0, at(main, 3, 6)), ("Local", 0, at(file, 8, 6)),
            ("Send", 0, at(types, 3, 6)), ("DEFAULT_MODE", 0, at(types, 4, 9)),
            ("memset", 0, at(file, 3, 8)),
        ]:
            h.click(links(word)[i])
            if word == "memset":
                assert "memset" in h.take("winc/notify")["params"]["message"]
            h.jump(location)
            wait_preview(h, "Inspect")
            assert "已锁定" in h.screen
        def action(prefix, suffix):
            key, = [n["id"] for n in all_nodes(json.loads(h.screen))
                    if n.get("id", "").startswith(prefix + "-") and n["id"].endswith("-" + suffix)]
            return key

        def selected(word):
            heading = find_id(json.loads(h.screen), "selected-symbol")
            assert heading["spans"][0]["text"] == word
            assert h.screen.count("#08665f") == 1 and "已锁定" in h.screen

        h.click(links("cfg")[1])
        h.jump(at(file, 2, 11))
        wait_preview(h, "Inspect")
        selected("cfg")
        assert h.screen.count("#d6eee8") == 3
        obsolete = action("sel", "refs")
        # Go back to the precise Chinese/emoji-prefixed occurrence, not the declaration.
        h.click(action("pos", "back"))
        h.jump(at(file, 3, source.splitlines()[2].index("cfg") + 1))
        wait_preview(h, "Inspect")
        h.click(action("pos", "forward"))
        h.jump(at(file, 2, 11))
        wait_preview(h, "Inspect")
        h.click(links("level")[0])
        h.jump(at(types, 1, 22))
        wait_preview(h, "Inspect")
        selected("level")
        assert h.screen.count("#d6eee8") == 1
        h.click(obsolete)
        h.click(action("sel", "owner"))
        h.jump(at(types, 1, 31))
        wait_preview(h, "Inspect")
        h.click(action("sel", "writes"))
        h.take("winc/render", lambda _: "report-tree" in h.screen)
        assert "Settings.level" in h.screen and "✓ 写入" in h.screen and file.name in h.screen
        h.click("report-close")
        wait_preview(h, "Inspect")
        selected("level")
        h.click(action("sel", "clear"))
        wait_preview(h, "Inspect")
        assert not find_id(json.loads(h.screen), "selected-symbol")
        assert "#08665f" not in h.screen
        h.click(action("pos", "dismiss"))
        wait_preview(h, "Inspect")
        assert "-dismiss" not in h.screen
        old = links("cfg")[1]
        h.click(links("Duplicate")[0])
        h.take("winc/render", lambda _: "candidate-tree" in h.screen)
        rows = find_id(json.loads(h.screen), "candidate-tree")["items"]
        assert {x["detail"] for x in rows} == {first.name, second.name}
        pick = next(x for x in rows if x["detail"] == second.name)
        h.send("winc/click", dict(page="explore", id="candidate-tree", item=pick["id"]))
        h.jump(at(second, 2, 6))
        h.take("winc/render", lambda _: "candidate-tree" not in h.screen)
        assert find_id(json.loads(h.screen), "preview-symbol")["text"] == "Inspect"
        selected("Duplicate")
        assert action("sel", "peek")
        assert "-center\"" not in h.screen
        h.click(links("Duplicate")[0])
        h.take("winc/render", lambda _: "candidate-tree" in h.screen)
        press(h.plugin, h.graph, "Start", "peek")
        wait_preview(h, "Start")
        assert not find_id(json.loads(h.screen), "candidate-tree")
        h.send("winc/click", dict(page="explore", id="candidate-tree", item=pick["id"]))
        h.click(old)
        h.click(links("Inspect")[0])
        h.jump(at(file, 1, 6))
    print("PASS: preview links use unsaved C/C++ snapshots, scope, fields, macros, candidates, fallback and locked graph")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path, required=True)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        exercise(args.exe.resolve(), Path(tmp).resolve())
        exercise_links(args.exe.resolve(), Path(tmp).resolve())
