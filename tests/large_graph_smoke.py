"""High fan-in with real index, macro provenance, pagination and navigation."""
from pathlib import Path
import argparse
import json
from statistics import median
from time import perf_counter
import tempfile

from index_smoke import at, names, put, snapshot
from manual_smoke import counters, panel, session
from smoke import press


def controls(items):
    for item in items:
        yield item
        yield from controls(item.get("children", []))


def ids(h, prefix):
    return [item["id"] for item in controls(json.loads(h.screen))
            if item.get("id", "").startswith(prefix)]


def graph(h):
    h.take("winc/render", lambda _: h.graph and "Target" in names(h.graph))


def click(h, key):
    h.click(key)
    graph(h)


def page(h, prefix, offset):
    key, = [k for k in ids(h, prefix) if k.endswith("-" + str(offset))]
    h.click(key)
    h.take("winc/render")


def all_callers(h, expected):
    seen = set()
    while True:
        batch = names(h.graph) - {"Target", "Output"}
        assert batch and not (seen & batch)
        seen.update(batch)
        for s in h.graph["hotspots"]:
            if s["id"].startswith("go-") and s["tooltip"].startswith("Client"):
                assert "via WRAP" in s["tooltip"] and "Target" in s["tooltip"]
        next_key = next((s["id"] for s in h.graph["hotspots"]
                         if s["id"].startswith("left-") and s["tooltip"] == "下一组"), None)
        if not next_key:
            break
        click(h, next_key)
    assert seen == expected


def export(h):
    h.click("graph-export-json")
    request = h.take("winc/writeFile")
    data = json.loads(request["params"]["text"])
    h.take("winc/notify")
    h.send(id=request["id"], result={})
    h.take("winc/notify")
    graph(h)
    return [n for n in data["nodes"] if n["direction"] == "in"]


def fixture(base):
    root = base / "project"
    main = put(root, "main.c", "void Target(void){ Output(); }\nvoid Output(void){}\n")
    put(root, "wrapper.h", "#define WRAP() Target()\n")
    count = 513
    expected = {f"Client{i:03}" for i in range(count)}
    body = ""
    for n in range(count):
        calls = "WRAP(); " * (101 if n == count - 1 else 1)
        body += f"void Client{n:03}(void){{ {calls} }}\nvoid Caller{n:03}(void){{ Client{n:03}(); }}\n"
    remote = put(root, "calls.c", body)
    state = snapshot(1, main, "Target")
    return root, state, remote, body, expected


def benchmark(before, after, base):
    """Measure process round trips on the same saved index, excluding host painting."""
    root, state, *_ = fixture(base)
    for first, exe in [(True, before), (False, after)]:
        with session(exe, base, root) as h:
            panel(h, state, "建立工程索引" if first else "已读取本地索引")
            if first:
                h.rebuild()
                h.take("winc/render", lambda _: h.graph and "工程索引完成" in h.screen, timeout=90)
            rows = export(h)
            samples = []
            for _ in range(5):
                start = perf_counter()
                h.click("graph-apply")
                h.take("winc/render", lambda _: h.graph and "Target" in names(h.graph), timeout=90)
                samples.append(round((perf_counter() - start) * 1000, 3))
            print(json.dumps(dict(build="before" if first else "after", callers=len(rows),
                                  sites=sum(len(r["sites"]) for r in rows),
                                  samples_ms=samples, median_ms=median(samples))))


def exercise(exe, base):
    root, state, remote, body, expected = fixture(base)
    count = len(expected)
    with session(exe, base, root) as h:
        panel(h, state, "建立工程索引")
        h.rebuild()
        h.take("winc/render", lambda _: h.graph and "工程索引完成" in h.screen, timeout=20)
        rows = export(h)
        assert {r["name"] for r in rows} == expected
        assert sum(len(r["sites"]) for r in rows) == count + 100
        assert all(r["via"]["macros"] == ["WRAP"] for r in rows)
        # A non-timing guard: unlike machine-specific wall time, the read count
        # must not grow with 513 callers that share one source and one header.
        reads = counters(h)[0]
        click(h, "graph-apply")
        assert counters(h)[0] - reads < count
        all_callers(h, expected)
        # Walk the actual process's grouped graph. Both directions are present,
        # but only the chosen file should be open. The exported graph is unchanged.
        click(h, "graph-options")
        click(h, "graph-group-file")
        click(h, "graph-options")
        assert names(h.graph) == {"Target"}
        bucket, = [s for s in h.graph["hotspots"] if s["id"].startswith("bucket-")
                   and "calls.c" in s["tooltip"]]
        assert str(count) in bucket["tooltip"] and str(count + 100) in bucket["tooltip"]
        click(h, bucket["id"])
        all_callers(h, expected)
        click(h, "groups-close")
        assert names(h.graph) == {"Target"}
        assert export(h) == rows
        click(h, "groups-open")
        all_callers(h, expected)
        click(h, "graph-group-none")
        all_callers(h, expected)
        click(h, "lock")
        press(h.plugin, h.graph, "Client512", "site")
        graph(h)
        page(h, "choices-", 48)
        page(h, "choices-", 96)
        jump, = [key for key in ids(h, "choose-") if key.endswith("-100")]
        h.click(jump)
        h.jump(at(remote, 1025, body.splitlines()[1024].rindex("WRAP") + 1))
        graph(h)
        press(h.plugin, h.graph, "Client512")
        h.jump(at(remote, 1025, 6))
        graph(h)
        assert "已锁定" in h.screen
        press(h.plugin, h.graph, "Client512", "peek")
        read = h.take("winc/readFile")
        assert Path(read["params"]["path"]) == remote
        h.send(id=read["id"], result={"text": body})
        h.take("winc/render", lambda _: "工作区文件" in h.screen and "关闭预览" in h.screen)
        press(h.plugin, h.graph, "Client512", "peek")
        graph(h)
        click(h, "collapse-all")
        h.send("winc/pageResized", dict(page="explore", width=285, height=660))
        graph(h)
        for layout, prefix in [("layout", "go-"), ("trace", "step-")]:
            h.click(layout)
            h.take("winc/render")
            rendered = set()
            for n in range(0, count, 48):
                if n:
                    page(h, "left-", n)
                rendered.update(int(k.split("-")[-1]) for k in ids(h, prefix)
                                if not k.endswith("-root"))
                assert len(ids(h, prefix)) <= 50
            assert rendered == set(range(count + 1))
            h.click(layout)
            h.take("winc/render")
            click(h, "collapse-all")
        h.send("winc/submit", dict(page="explore", id="exclude-names", value="Client0*,Client1*,Client2*,Client3*,Client4*"))
        graph(h)
        all_callers(h, {n for n in expected if n.startswith("Client5")})
        click(h, "graph-clear")
        click(h, "expand-all")
        assert "正在展开" in h.screen
        click(h, "collapse-all")
        assert "正在展开" not in h.screen
        click(h, "expand-all")
        h.take("winc/render", lambda _: "正在展开" not in h.screen)
        expanded = export(h)
        assert len(expanded) == 2 * count
        assert {n["name"] for n in expanded if n["depth"] == 2} == {
            f"Caller{i:03}" for i in range(count)}
        click(h, "collapse-all")
        all_callers(h, expected)
    with session(exe, base, root) as h:
        panel(h, state, "已读取本地索引")
        for n in range(2):
            put(root, "other.c", f"void Unrelated{n}(void){{}}\n")
            h.click("sync-index")
            h.take("winc/render", lambda _: "工程索引完成" in h.screen and "停止索引" not in h.screen)
            rows = export(h)
            assert len(rows) == count and sum(len(r["sites"]) for r in rows) == count + 100
            assert all(r["via"]["macros"] == ["WRAP"] for r in rows)
    print("PASS large graph: all direct callers, macro sites, bounded I/O, paging, navigation, filters, cancel, expand, reuse")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("exe", type=Path)
    parser.add_argument("--benchmark-against", type=Path, help="Compare with a previous release on a shared index")
    args = parser.parse_args()
    current = [args.exe.resolve(), "--editor-colors"]
    with tempfile.TemporaryDirectory() as tmp:
        if args.benchmark_against:
            benchmark([args.benchmark_against.resolve(), "--editor-colors"], current, Path(tmp))
        else:
            exercise(current, Path(tmp))
