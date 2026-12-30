"""Compare two release processes on the same synthetic workspace. No user files."""
import argparse
import json
from pathlib import Path
from statistics import median
import tempfile
from time import perf_counter

from manual_smoke import session
from index_smoke import put


def measure(exe, base, workspace, expected, check_bar):
    with session(exe, base, workspace) as h:
        h.send("winc/pageOpened", dict(page="explore", width=336))
        h.authorize()
        h.take("winc/render", lambda _: "建立工程索引" in h.screen or "重建索引" in h.screen)
        started = perf_counter()
        h.click("reindex")
        samples = []
        bars = 0
        while True:
            message = h.take("winc/render", timeout=120)
            if "工程索引完成" in h.screen and "停止索引" not in h.screen:
                break
            assert "失败" not in h.screen, h.screen[:250]
            for node in message["params"]["nodes"]:
                if node.get("id") == "index-progress":
                    bars += 1
                    if node["value"] is not None:
                        assert 0 <= node["value"] <= 1 and f"/{expected}" in node["text"]
                        samples.append(node["value"])
        duration = perf_counter() - started
        if check_bar:
            assert bars and samples == sorted(samples)
        candidates = list((base / "CodeScope/indexes").glob("*.json")) if (base / "CodeScope/indexes").is_dir() else []
        sibling = workspace.parent / f"{workspace.name}.codescope" / "index.json"
        if sibling.is_file():
            candidates.append(sibling)
        assert candidates, (base, sibling)
        cache = max(candidates, key=lambda p: p.stat().st_mtime_ns)
        data = json.loads(cache.read_bytes())
        assert len(data["files"]) == expected and not data["skipped"]
        data["files"].sort()
        print(exe.name, f"{duration:.3f}s", "progress frames", bars, "samples", samples[:6], flush=True)
        # This fixture contains only functions and macros. Compare their
        # payload across v3/v4 without treating a format bump as a data change.
        data.pop("stamps", None)
        if data["format"] == 4:
            assert data.pop("symbols") == {}
            data["format"] = 3
        return duration, data


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--before", type=Path, required=True)
    parser.add_argument("--after", type=Path, required=True)
    parser.add_argument("--files", type=int, default=3823)
    parser.add_argument("--rounds", type=int, default=3)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp).resolve()
        workspace = root/"project"
        for i in range(args.files):
            source = f"#define LIMIT_{i} 128U\n" + "".join(
                f"int sample_{i}_{n}(int x) {{ return x < LIMIT_{i} ? read_{n}(x) : clamp(x); }}\n"
                for n in range(12))
            put(workspace, f"unit_{i%32}/board_{i}.c", source)
        times = [[], []]
        reference = None
        # Populate filesystem and executable caches equally before timed passes.
        for which, binary in enumerate((args.before, args.after)):
            print("warmup", end=" ", flush=True)
            measure(binary.resolve(strict=True), root/str(which), workspace, args.files, bool(which))
        for n in range(args.rounds):
            for which in ([0, 1] if n % 2 == 0 else [1, 0]):
                exe = (args.before, args.after)[which].resolve(strict=True)
                elapsed, data = measure(exe, root/str(which), workspace, args.files, bool(which))
                if reference is None:
                    reference = data
                assert data == reference, "index contents differ"
                times[which].append(elapsed)
                del data
        old, new = map(median, times)
        print(f"{args.files} files, {args.rounds} rounds, identical catalogs. Median {old:.3f}s -> {new:.3f}s ({old/new:.2f}x)")


if __name__ == "__main__":
    main()
