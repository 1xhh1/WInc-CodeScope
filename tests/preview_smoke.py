"""Real-process smoke test for full function and macro eye previews."""
import argparse
import json
import sys
import tempfile
from pathlib import Path

from index_smoke import press, put, snapshot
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


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path, required=True)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        exercise(args.exe.resolve(), Path(tmp).resolve())
